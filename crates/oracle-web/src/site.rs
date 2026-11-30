//! The site, laid out as GitHub Pages published it: the landing pages from `SITE_DIR` at the root
//! (English, Russian under `/ru/`), the guide's two books from `GUIDE_DIR` under `/guide/en/` and
//! `/guide/ru/`, and the guide's pictures from `IMAGES_DIR`: under `/images/` for the landing pages,
//! and under `/guide/images/`, where the books' `../images/<lang>/` links lead.
//!
//! Paths resolve the way Pages resolved them, so the pages' relative links keep working: a
//! directory is its `index.html`, a directory named without the trailing slash redirects to it
//! (relative links in the page need it), and a directory without an `index.html` is a 404, as is
//! any file or directory whose name starts with a dot. A missing page is answered with a 404 page
//! when there is one: under `/guide/en/` and `/guide/ru/` the book's own, elsewhere
//! `SITE_DIR/404.html`. tower-http's `ServeFile` sends the files, with `ETag`/`Last-Modified`,
//! conditional requests and ranges.
//!
//! The ways in lead to the reader's language: `/` keeps an English reader and sends a Russian one
//! on to `/ru/`, and `/guide/`, which has no page of its own, sends each reader to their book. The
//! reader's language is the one they last picked on a language switch (the `lang` cookie the
//! pages' script sets), else the first of the two their browser asks for (`Accept-Language`, which
//! browsers fill from the system's languages), else English. A path that names its language is
//! served as it is, whatever the reader's: that is how a link, or the switch itself, reaches the
//! other language.
//!
//! A page loaded counts a view, and a visitor if it is a new one that day ([`crate::usage`]); one
//! loaded from a link tagged with where it was published, `?from=reddit` (the tag of a [`Source`]),
//! counts a visit for that tag and its visitor too, and any other tag counts nothing. Only a GET of
//! an HTML page counts: not the files a page uses, not a missing page, not a HEAD, which only
//! checks the link, and not the guide's `toc.html`, the frame each of its pages loads. A page counts
//! where it's served, so the redirects on the way keep the query -- `/` to `/ru/` too -- and the
//! page's script can carry the tag on to the download links.
//!
//! A page a person loads -- not a bot's load ([`crate::bots`]) -- also moves the visitor's row of
//! the day ([`crate::rows::SiteDay`]) and carries the visitor cookie ([`crate::visitors`]): when
//! the request has none that holds an id, the page sets a new one, and the id is the row's key.
//! Only the pages that count carry the cookie, and only on the page itself.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use percent_encoding::percent_decode_str;
use tower_http::services::ServeFile;

use crate::App;
use crate::distinct::Who;
use crate::rows::Visit;
use crate::stats::Source;
use crate::{usage, visitors};

/// Pages must show an edit at once: browsers ask again every time (a 304 when nothing changed).
const PAGE_CACHE: &str = "no-cache";
/// Styles, scripts, fonts and pictures may wait a little, as they did on Pages.
const ASSET_CACHE: &str = "public, max-age=600";
/// What a way in's answer depends on ([`preferred`]): a cache must keep one per reader's headers,
/// or it would send one reader on to another's language.
const LANGUAGE_VARY: &str = "Accept-Language, Cookie";

pub struct Site {
    site: PathBuf,
    guide: PathBuf,
    images: PathBuf,
}

/// Where a request path leads.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    File(PathBuf),
    /// A directory with an `index.html`, named without its trailing slash.
    Directory,
    Missing,
}

/// The two languages of the site and of the guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    En,
    Ru,
}

impl Language {
    /// The language `tag` names, in any case: a cookie's value, or a language range's primary
    /// subtag.
    fn named(tag: &[u8]) -> Option<Language> {
        if tag.eq_ignore_ascii_case(b"en") {
            Some(Language::En)
        } else if tag.eq_ignore_ascii_case(b"ru") {
            Some(Language::Ru)
        } else {
            None
        }
    }

    /// Its code, which names the directories of its pages: `/ru/`, `/guide/en/`.
    fn code(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Ru => "ru",
        }
    }
}

impl Site {
    pub fn new(site: PathBuf, guide: PathBuf, images: PathBuf) -> Site {
        Site {
            site,
            guide,
            images,
        }
    }

    /// The directory a request path's files come from, and the rest of the path under it.
    /// `/guide/images` comes before `/guide`: the books' pictures are `IMAGES_DIR`'s, as the
    /// landing pages' are.
    fn mount<'a>(&'a self, path: &'a str) -> (&'a Path, &'a str) {
        for (prefix, root) in [
            ("/guide/images", &self.images),
            ("/guide", &self.guide),
            ("/images", &self.images),
        ] {
            if let Some(rest) = path.strip_prefix(prefix)
                && (rest.is_empty() || rest.starts_with('/'))
            {
                return (root, rest);
            }
        }
        (&self.site, path)
    }
}

/// Resolves `path` (as the request has it, percent-encoded) under `root`.
async fn resolve(root: &Path, path: &str) -> Target {
    let Ok(path) = percent_decode_str(path).decode_utf8() else {
        return Target::Missing;
    };
    let mut file = root.to_path_buf();
    for segment in path.split('/').filter(|segment| !segment.is_empty()) {
        let mut components = Path::new(segment).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) if !segment.starts_with('.') => file.push(segment),
            _ => return Target::Missing,
        }
    }
    let Ok(metadata) = tokio::fs::metadata(&file).await else {
        return Target::Missing;
    };
    let named_as_directory = path.ends_with('/');
    if metadata.is_dir() {
        let index = file.join("index.html");
        match tokio::fs::metadata(&index).await {
            Ok(index_metadata) if index_metadata.is_file() => {
                if named_as_directory {
                    Target::File(index)
                } else {
                    Target::Directory
                }
            }
            _ => Target::Missing,
        }
    } else if metadata.is_file() && !named_as_directory {
        Target::File(file)
    } else {
        Target::Missing
    }
}

/// Every path the API doesn't claim.
pub async fn serve(State(app): State<Arc<App>>, request: Request) -> Response {
    let path = request.uri().path();
    // `/` only for a page load: another method gets the page's 405, whatever the language.
    let home = path == "/" && matches!(*request.method(), Method::GET | Method::HEAD);
    let guide = matches!(path, "/guide" | "/guide/" | "/guide/index.html");
    if !home && !guide {
        return answer(&app, request).await;
    }
    let language = preferred(request.headers());
    let location = if guide {
        Some(format!("/guide/{}/", language.code()))
    } else {
        (language == Language::Ru).then(|| "/ru/".to_owned())
    };
    // A 302, not a 301: the way leads elsewhere for another reader, or after the next pick.
    let mut response = match location {
        // The page it leads to counts the visit and its script reads the tag: the query goes along.
        Some(location) => redirect(StatusCode::FOUND, location, request.uri().query()),
        None => answer(&app, request).await,
    };
    let headers = response.headers_mut();
    headers.insert(header::VARY, HeaderValue::from_static(LANGUAGE_VARY));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(PAGE_CACHE));
    response
}

/// `request` answered from the directories: the file its path names, the redirect of a directory
/// named without its slash, or a 404. A page it serves counts a view and, when its link is tagged,
/// a visit; a person's first page gives them the visitor cookie.
async fn answer(app: &Arc<App>, request: Request) -> Response {
    let uri = request.uri().clone();
    let (root, rest) = app.site.mount(uri.path());
    match resolve(root, rest).await {
        Target::File(file) => {
            let cookie = if is_page(&file) {
                page_loaded(app, &request, &file)
            } else {
                None
            };
            let mut response = send(file, request).await;
            if let Some(cookie) = cookie {
                response.headers_mut().append(header::SET_COOKIE, cookie);
            }
            response
        }
        Target::Directory => redirect(
            StatusCode::MOVED_PERMANENTLY,
            format!("{}/", uri.path()),
            uri.query(),
        ),
        Target::Missing => not_found(&app.site, uri.path(), request.method()).await,
    }
}

/// A redirect to `location`, with the request's `query` when it's kept.
fn redirect(status: StatusCode, mut location: String, query: Option<&str>) -> Response {
    if let Some(query) = query {
        location.push('?');
        location.push_str(query);
    }
    (status, [(header::LOCATION, location)]).into_response()
}

/// Counts a page load: a GET of an HTML page other than the guide's `toc.html`, which each of its
/// pages loads as a frame. A HEAD doesn't count: browsers load pages with a GET, and a HEAD only
/// checks the link. Answers the `Set-Cookie` that gives the visitor an id, when the request came
/// with none that is one; a bot gets no cookie.
fn page_loaded(app: &Arc<App>, request: &Request, file: &Path) -> Option<HeaderValue> {
    if request.method() != Method::GET || file.file_name().is_some_and(|name| name == "toc.html") {
        return None;
    }
    let who = Who::of(request);
    let query = request.uri().query();
    let tag = query.and_then(Source::in_query);
    if who.bot() {
        usage::page_loaded(app, who, tag, None);
        return None;
    }
    let headers = request.headers();
    let known = visitors::cookie_id(headers);
    let new = known.is_none();
    let (id, cookie) = match known {
        Some(id) => (Some(id), None),
        None => match visitors::new_id() {
            Some(id) => {
                let cookie = app.origin.cookie(&id);
                (Some(id), Some(cookie))
            }
            None => (None, None),
        },
    };
    let visit = id.map(|id| {
        let visit = Visit {
            pages: 1,
            source: app.origin.source(query, headers),
            lang: Some(page_language(request.uri().path()).code()),
            downloaded: false,
            new,
        };
        (id, visit)
    });
    usage::page_loaded(app, who, tag, visit);
    cookie
}

/// The language of the page at `path`: the Russian landing pages are under `/ru/`, the Russian
/// book under `/guide/ru/`, and every other page is English.
fn page_language(path: &str) -> Language {
    if path == "/ru" || path.starts_with("/ru/") {
        return Language::Ru;
    }
    book(path).unwrap_or(Language::En)
}

/// The language a request's reader prefers: the one they last picked on a language switch, else
/// the first of the two their browser asks for, else English.
fn preferred(headers: &HeaderMap) -> Language {
    picked(headers)
        .or_else(|| asked(headers))
        .unwrap_or(Language::En)
}

/// The `lang` cookie: the language the reader last picked on a language switch. Only the pages'
/// script sets it, and a value it doesn't write is no pick. Read as bytes: a cookie another page
/// set may hold anything, and must not hide this one.
fn picked(headers: &HeaderMap) -> Option<Language> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .flat_map(|cookies| cookies.as_bytes().split(|&byte| byte == b';'))
        .find_map(|cookie| {
            let (name, value) = name_value(cookie)?;
            if name != b"lang" {
                return None;
            }
            // A value may come quoted (RFC 6265, 4.1.1).
            let value = value
                .strip_prefix(b"\"")
                .and_then(|value| value.strip_suffix(b"\""))
                .unwrap_or(value);
            Language::named(value)
        })
}

/// The first of the two languages the browser asks for: of the ranges naming them, the one it
/// weighs highest, the earlier of equals. The region doesn't matter (`ru-RU` is `ru`); `q=0`
/// refuses a language rather than asks for it; `*` names neither; and a range whose weight isn't
/// one can't be ranked, so it is skipped.
fn asked(headers: &HeaderMap) -> Option<Language> {
    let ranges = headers
        .get_all(header::ACCEPT_LANGUAGE)
        .iter()
        .flat_map(|ranges| ranges.as_bytes().split(|&byte| byte == b','));
    let mut first: Option<(f32, Language)> = None;
    for range in ranges {
        let mut parts = range.split(|&byte| byte == b';');
        let tag = parts.next().unwrap_or_default().trim_ascii();
        let primary = tag
            .split(|&byte| byte == b'-' || byte == b'_')
            .next()
            .unwrap_or_default();
        let Some(language) = Language::named(primary) else {
            continue;
        };
        let Some(weight) = weight(parts) else {
            continue;
        };
        if weight > 0.0 && first.is_none_or(|(highest, _)| weight > highest) {
            first = Some((weight, language));
        }
    }
    first.map(|(_, language)| language)
}

/// A language range's weight, from its parameters (RFC 9110, 12.4.2): 1 without a `q`, `None`
/// when its `q` isn't a number from 0 to 1.
fn weight<'a>(mut parameters: impl Iterator<Item = &'a [u8]>) -> Option<f32> {
    let Some(q) = parameters.find_map(|parameter| {
        let (name, value) = name_value(parameter)?;
        name.eq_ignore_ascii_case(b"q").then_some(value)
    }) else {
        return Some(1.0);
    };
    std::str::from_utf8(q)
        .ok()?
        .parse::<f32>()
        .ok()
        .filter(|q| (0.0..=1.0).contains(q))
}

/// `pair` split at its first `=`, both sides trimmed: a cookie, or a parameter.
pub(crate) fn name_value(pair: &[u8]) -> Option<(&[u8], &[u8])> {
    let equals = pair.iter().position(|&byte| byte == b'=')?;
    Some((pair[..equals].trim_ascii(), pair[equals + 1..].trim_ascii()))
}

/// Whether `file` is a page, which a reader loads, rather than a file a page uses: HTML.
fn is_page(file: &Path) -> bool {
    file.extension()
        .is_some_and(|extension| extension == "html")
}

/// `file` as `ServeFile` sends it, with the site's caching and text charset.
async fn send(file: PathBuf, request: Request) -> Response {
    let page = is_page(&file);
    let mut response = match ServeFile::new(file).try_call(request).await {
        Ok(response) => response.map(Body::new),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return StatusCode::NOT_FOUND.into_response();
        }
        Err(error) => {
            tracing::error!(%error, "couldn't read a site file");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };
    let status = response.status();
    let headers = response.headers_mut();
    // A 304 carries it too: the browser's copy gets its caching from the latest answer.
    if status.is_success() || status == StatusCode::NOT_MODIFIED {
        let cache = if page { PAGE_CACHE } else { ASSET_CACHE };
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    }
    // The site's texts are UTF-8, but a type without a charset leaves the browser guessing: a
    // Russian .txt would show as mojibake.
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .filter(|value| value.starts_with("text/") || value.starts_with("application/javascript"))
        .filter(|value| !value.contains("charset"))
        .and_then(|value| HeaderValue::from_str(&format!("{value}; charset=utf-8")).ok());
    if let Some(content_type) = content_type {
        headers.insert(header::CONTENT_TYPE, content_type);
    }
    response
}

/// A 404 for the missing `path`, with a 404 page when there is one: under `/guide/en/` and
/// `/guide/ru/` the book's own, in its language and with its sidebar, else the site's.
async fn not_found(site: &Site, path: &str, method: &Method) -> Response {
    if let Some(language) = book(path) {
        let mut page = site.guide.join(language.code());
        page.push("404.html");
        if let Some(response) = page_404(page, method).await {
            return response;
        }
    }
    page_404(site.site.join("404.html"), method)
        .await
        .unwrap_or_else(|| StatusCode::NOT_FOUND.into_response())
}

/// The book a path is in: `/guide/ru/...` is in the Russian one.
fn book(path: &str) -> Option<Language> {
    let (code, _) = path.strip_prefix("/guide/")?.split_once('/')?;
    [Language::En, Language::Ru]
        .into_iter()
        .find(|language| language.code() == code)
}

/// `page` sent as a 404, without the validators and ranges that belong to the page rather than to
/// the missing path; `None` when it can't be sent.
async fn page_404(page: PathBuf, method: &Method) -> Option<Response> {
    let method = if method == Method::HEAD {
        Method::HEAD
    } else {
        Method::GET
    };
    let request = Request::builder()
        .method(method)
        .uri("/404.html")
        .body(Body::empty())
        .expect("a fixed request is valid");
    let mut response = match ServeFile::new(page).try_call(request).await {
        Ok(response) if response.status() == StatusCode::OK => response.map(Body::new),
        _ => return None,
    };
    *response.status_mut() = StatusCode::NOT_FOUND;
    let headers = response.headers_mut();
    for validator in [header::ETAG, header::LAST_MODIFIED, header::ACCEPT_RANGES] {
        headers.remove(validator);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(PAGE_CACHE));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    Some(response)
}

/// tower-http's validators are strong, and stay so on a gzip or br body; a compressed body is a
/// different representation, so its validator must be weak (RFC 9110, 8.8.1). Conditional
/// requests still match: `If-None-Match` compares weakly.
pub async fn weaken_encoded_etag(mut response: Response) -> Response {
    if response.headers().contains_key(header::CONTENT_ENCODING)
        && let Some(etag) = response.headers().get(header::ETAG)
        && !etag.as_bytes().starts_with(b"W/")
    {
        let mut weak = b"W/".to_vec();
        weak.extend_from_slice(etag.as_bytes());
        if let Ok(weak) = HeaderValue::from_bytes(&weak) {
            response.headers_mut().insert(header::ETAG, weak);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use oracle_protocol::Day;

    use super::*;
    use crate::rows::{Kind, SiteDay};
    use crate::stats::snapshots;
    use crate::{Config, moscow, owners};

    #[tokio::test]
    async fn paths_resolve_as_on_github_pages() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        std::fs::create_dir_all(path.join("ru")).unwrap();
        std::fs::create_dir_all(path.join("ui")).unwrap();
        std::fs::create_dir_all(path.join(".git")).unwrap();
        std::fs::write(path.join("index.html"), "en").unwrap();
        std::fs::write(path.join("ru/index.html"), "ru").unwrap();
        std::fs::write(path.join("ui/base.css"), "css").unwrap();
        std::fs::write(path.join("ui/имя файла.txt"), "txt").unwrap();
        std::fs::write(path.join(".git/config"), "secret").unwrap();

        assert_eq!(
            resolve(path, "/").await,
            Target::File(path.join("index.html"))
        );
        assert_eq!(resolve(path, "").await, Target::Directory);
        assert_eq!(
            resolve(path, "/ru/").await,
            Target::File(path.join("ru/index.html"))
        );
        assert_eq!(resolve(path, "/ru").await, Target::Directory);
        assert_eq!(
            resolve(path, "/ui/base.css").await,
            Target::File(path.join("ui/base.css"))
        );
        assert_eq!(
            resolve(
                path,
                "/ui/%D0%B8%D0%BC%D1%8F%20%D1%84%D0%B0%D0%B9%D0%BB%D0%B0.txt"
            )
            .await,
            Target::File(path.join("ui/имя файла.txt"))
        );
        // A directory without index.html, a file named as a directory, and anything outside.
        for missing in [
            "/ui/",
            "/ui",
            "/ui/base.css/",
            "/nope.html",
            "/../index.html",
            "/ru/%2e%2e/%2e%2e/etc/passwd",
            "/.git/config",
            "/ui/..%2Fbase.css",
            "/%ff",
        ] {
            assert_eq!(resolve(path, missing).await, Target::Missing, "{missing}");
        }
    }

    /// The language [`preferred`] gives a request with `headers`, sent in this order.
    fn preferred_for(headers: &[(header::HeaderName, &str)]) -> Language {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(name, HeaderValue::from_bytes(value.as_bytes()).unwrap());
        }
        preferred(&map)
    }

    #[test]
    fn a_language_picked_on_a_switch_beats_the_browsers() {
        use Language::{En, Ru};
        use header::{ACCEPT_LANGUAGE, COOKIE};

        assert_eq!(
            preferred_for(&[(COOKIE, "lang=ru"), (ACCEPT_LANGUAGE, "en-US,en;q=0.9")]),
            Ru
        );
        assert_eq!(
            preferred_for(&[(COOKIE, "lang=en"), (ACCEPT_LANGUAGE, "ru-RU,ru;q=0.9")]),
            En
        );
        // Among other cookies however spaced, on any of several Cookie lines, next to a cookie
        // that isn't ASCII, quoted.
        for cookies in [
            &[(COOKIE, "theme=dark;lang=ru ;  seen=1")][..],
            &[(COOKIE, "theme=dark"), (COOKIE, " lang = ru ")],
            &[(COOKIE, "имя=значение; lang=ru")],
            &[(COOKIE, "lang=\"ru\"")],
        ] {
            let mut headers = cookies.to_vec();
            headers.push((ACCEPT_LANGUAGE, "en"));
            assert_eq!(preferred_for(&headers), Ru, "{cookies:?}");
        }
        // A value the switch doesn't write is no pick: the browser's language counts.
        for cookie in ["lang=de", "lang=", "lang", "xlang=ru"] {
            for (asked, language) in [("ru", Ru), ("en", En)] {
                assert_eq!(
                    preferred_for(&[(COOKIE, cookie), (ACCEPT_LANGUAGE, asked)]),
                    language,
                    "{cookie} {asked}"
                );
            }
        }
    }

    #[test]
    fn the_browsers_first_language_of_the_two_counts() {
        use Language::{En, Ru};
        use header::ACCEPT_LANGUAGE;

        for (asked, language) in [
            ("ru-RU,ru;q=0.9,en-US;q=0.8,en;q=0.7", Ru),
            ("en-GB,en;q=0.9,ru;q=0.8", En),
            // By weight, other languages aside, the header's order breaking ties.
            ("en;q=0.5, ru;q=0.8", Ru),
            ("de-DE, de;q=0.9, ru;q=0.3, en;q=0.2", Ru),
            ("uk, en-US;q=0.5, ru;q=0.500", En),
            ("ru, en", Ru),
            ("en, ru", En),
            // Any region or script, in any case.
            ("RU-ua", Ru),
            ("ru_RU", Ru),
            ("sr-Latn-RS, ru-Cyrl-RU;q=0.4, en-Latn-US;q=0.3", Ru),
            // `*` is any other language, neither of the two.
            ("*, ru;q=0.5", Ru),
            // A range that can't be read doesn't hide the next.
            ("en;q=abc, ru;q=0.5", Ru),
            ("ру-РУ, ru;q=0.5", Ru),
            (",, ;q=1, ru ; q = 0.5 ,", Ru),
        ] {
            assert_eq!(
                preferred_for(&[(ACCEPT_LANGUAGE, asked)]),
                language,
                "{asked}"
            );
        }
        // Several Accept-Language lines are one list.
        assert_eq!(
            preferred_for(&[(ACCEPT_LANGUAGE, "de"), (ACCEPT_LANGUAGE, "ru")]),
            Ru
        );
    }

    #[test]
    fn a_reader_asking_for_neither_gets_english() {
        use header::ACCEPT_LANGUAGE;

        assert_eq!(preferred_for(&[]), Language::En);
        for asked in [
            "*",
            "de-DE,de;q=0.9,*;q=0.5",
            // Rusyn.
            "rue",
            "ru;q=0",
            "de, ru-RU;q=0",
            "ru;q=2, ru;q=-1, ru;q=, ru;q=NaN, ru;q=inf",
            "ру, ;;, =",
        ] {
            assert_eq!(
                preferred_for(&[(ACCEPT_LANGUAGE, asked)]),
                Language::En,
                "{asked}"
            );
        }
    }

    /// The tags the published links carry.
    const TAGS: [&str; 9] = [
        "reddit", "forum", "discord", "youtube", "steam", "wiki", "lists", "creators", "article",
    ];

    /// A person's browser, as the tests that need one send it.
    const BROWSER: &str =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0";

    /// The service over throwaway directories: both landing pages, a stylesheet and the guide's
    /// two books.
    fn serving_pages() -> (Arc<App>, [tempfile::TempDir; 3]) {
        serving_pages_at(crate::Config::default().public_url)
    }

    /// [`serving_pages`], the service's address being `public_url`.
    fn serving_pages_at(public_url: String) -> (Arc<App>, [tempfile::TempDir; 3]) {
        let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
        for (dir, file) in [
            (0, "index.html"),
            (0, "ru/index.html"),
            (0, "ui/base.css"),
            (1, "en/index.html"),
            (1, "ru/index.html"),
            (1, "en/toc.html"),
        ] {
            let path = dirs[dir].path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        let app = App::new(Config {
            public_url,
            site_dir: dirs[0].path().to_owned(),
            guide_dir: dirs[1].path().to_owned(),
            images_dir: dirs[2].path().to_owned(),
            ..Config::default()
        })
        .unwrap();
        (app, dirs)
    }

    /// A request for `path` by `method`, from [`BROWSER`] unless `headers` bring another
    /// `user-agent`.
    fn request(method: Method, path: &str, headers: &[(&str, &str)]) -> Request {
        let mut request = Request::builder().method(method).uri(path);
        if !headers.iter().any(|(name, _)| *name == "user-agent") {
            request = request.header("user-agent", BROWSER);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.body(Body::empty()).unwrap()
    }

    /// `path` loaded the way a browser sending `headers` loads it: its redirects followed to the
    /// page.
    async fn load(app: &Arc<App>, path: &str, headers: &[(&str, &str)]) -> Response {
        let mut path = path.to_owned();
        for _ in 0..3 {
            let response = serve(State(app.clone()), request(Method::GET, &path, headers)).await;
            let Some(location) = response.headers().get(header::LOCATION) else {
                return response;
            };
            path = location.to_str().unwrap().to_owned();
        }
        panic!("still redirected at {path}");
    }

    /// The visits the links tagged `tag` brought today, as the day's counter holds them.
    async fn visits(app: &App, tag: &str) -> u64 {
        let now = moscow::now();
        let key = format!("oracle:stat:visit_{tag}:{}", Day::of(now));
        app.store.values(&[key], now).await.unwrap()[0]
    }

    #[tokio::test(start_paused = true)]
    async fn each_published_tag_counts_one_visit_however_its_link_leads_to_the_page() {
        let (app, _dirs) = serving_pages();
        let russian = ("accept-language", "ru-RU,ru;q=0.9,en;q=0.8");
        for (path, headers) in [
            // `/` sends a Russian reader on to `/ru/`, and keeps an English one.
            ("/?from=reddit", &[russian][..]),
            ("/?utm_source=feed&from=forum", &[][..]),
            // A directory named without its slash, and the guide's way in to a book.
            ("/ru?from=discord", &[][..]),
            ("/guide/?from=youtube", &[russian][..]),
            // A page's own address.
            ("/ru/?from=steam", &[][..]),
            ("/guide/en/?from=wiki", &[][..]),
            ("/index.html?from=lists", &[russian][..]),
            // Of several, the first `from` that names a source.
            ("/?from=evil&from=creators", &[][..]),
            ("/?from=article&from=reddit", &[][..]),
        ] {
            let page = load(&app, path, headers).await;
            assert_eq!(page.status(), StatusCode::OK, "{path}");
        }
        // The counts are made in the background: in once the runtime has nothing else to do.
        tokio::time::sleep(Duration::from_millis(1)).await;
        for tag in TAGS {
            assert_eq!(visits(&app, tag).await, 1, "{tag}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_unknown_tag_or_a_request_that_loads_no_page_counts_nothing() {
        let (app, _dirs) = serving_pages();
        for (method, path) in [
            (Method::GET, "/?from=evil"),
            (Method::GET, "/?source=reddit"),
            (Method::GET, "/?xfrom=reddit&q=from=reddit"),
            // A file a page uses, a missing page, and a check of the link.
            (Method::GET, "/ui/base.css?from=reddit"),
            (Method::GET, "/missing.html?from=reddit"),
            (Method::HEAD, "/?from=reddit"),
        ] {
            let request = request(method, path, &[]);
            serve(State(app.clone()), request).await;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
        for tag in TAGS.into_iter().chain(["evil"]) {
            assert_eq!(visits(&app, tag).await, 0, "{tag}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_counts_a_view_and_a_visitor_but_no_file_frame_or_link_check_does() {
        let (app, _dirs) = serving_pages();
        // One visitor loads three pages, a book's frame and a stylesheet, and asks for a page that
        // isn't there; another loads a page; a third only checks a link.
        for (method, path, client) in [
            (Method::GET, "/index.html", "203.0.113.1"),
            (Method::GET, "/ru/", "203.0.113.1"),
            (Method::GET, "/guide/en/", "203.0.113.1"),
            (Method::GET, "/guide/en/toc.html", "203.0.113.1"),
            (Method::GET, "/ui/base.css", "203.0.113.1"),
            (Method::GET, "/missing.html", "203.0.113.1"),
            (Method::GET, "/index.html", "203.0.113.2"),
            (Method::HEAD, "/index.html", "203.0.113.3"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("x-forwarded-for", client)
                .header("user-agent", "Mozilla/5.0 Firefox/130.0")
                .body(Body::empty())
                .unwrap();
            serve(State(app.clone()), request).await;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
        let now = moscow::now();
        let today = snapshots(&app.store, &[Day::of(now)], now)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(today.get("page_view"), 4);
        assert_eq!(today.get("uniq_site_day"), 2);
        // No tag, no visit.
        assert_eq!(today.sum("visit_"), 0);
        assert_eq!(today.sum("uniq_site_day_from_"), 0);
    }

    /// The `Set-Cookie` lines of `response`.
    fn set_cookies(response: &Response) -> Vec<String> {
        response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect()
    }

    /// The id a `Set-Cookie` line gives.
    fn given_id(cookie: &str) -> &str {
        let rest = cookie.strip_prefix("oracle_visitor=").unwrap();
        rest.split(';').next().unwrap()
    }

    /// `path` once, as `method`, with `headers` (a browser's User-Agent unless they bring one).
    async fn once(
        app: &Arc<App>,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
    ) -> Response {
        serve(State(app.clone()), request(method, path, headers)).await
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_gives_a_person_the_visitor_cookie_until_they_have_one() {
        let (app, _dirs) = serving_pages();
        let first = once(&app, Method::GET, "/", &[]).await;
        let cookies = set_cookies(&first);
        assert_eq!(cookies.len(), 1);
        let id = given_id(&cookies[0]).to_owned();
        assert!(visitors::is_id(id.as_bytes()));
        assert_eq!(
            cookies[0],
            format!(
                "oracle_visitor={id}; Max-Age=34214400; Path=/; HttpOnly; SameSite=Lax; Secure"
            )
        );
        // With the cookie -- among others, however spaced -- the pages set none.
        for mine in [
            format!("oracle_visitor={id}"),
            format!("lang=en; oracle_visitor={id}; theme=dark"),
            format!(" oracle_visitor = {id} "),
        ] {
            for path in ["/", "/ru/", "/guide/en/", "/index.html"] {
                let page = once(&app, Method::GET, path, &[("cookie", mine.as_str())]).await;
                assert_eq!(page.status(), StatusCode::OK, "{path}");
                assert!(set_cookies(&page).is_empty(), "{mine} {path}");
            }
        }
        // A conditional request, answered 304, is a page too: a browser that lost its cookie and
        // kept its cache gets one.
        let etag = first.headers()[header::ETAG].to_str().unwrap().to_owned();
        let revalidated = once(&app, Method::GET, "/", &[("if-none-match", etag.as_str())]).await;
        assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(set_cookies(&revalidated).len(), 1);
        // A cookie that holds no id, or isn't ours, is as good as none: the page gives a new id.
        for broken in [
            "oracle_visitor=",
            "oracle_visitor=nonsense",
            "oracle_visitor=0123456789ABCDEF0123456789ABCDEF",
            "lang=ru",
        ] {
            let page = once(&app, Method::GET, "/ru/", &[("cookie", broken)]).await;
            let cookies = set_cookies(&page);
            assert_eq!(cookies.len(), 1, "{broken}");
            assert_ne!(given_id(&cookies[0]), id, "{broken}");
        }
        // Nothing but a counted page carries it: not a file, a missing page, a check of the link
        // or a book's frame.
        for (method, path) in [
            (Method::GET, "/ui/base.css"),
            (Method::GET, "/missing.html"),
            (Method::HEAD, "/"),
            (Method::HEAD, "/ru/"),
            (Method::GET, "/guide/en/toc.html"),
            (Method::GET, "/ru"),
        ] {
            let answer = once(&app, method, path, &[]).await;
            assert!(set_cookies(&answer).is_empty(), "{path}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_cookie_is_secure_only_when_the_service_is_served_over_https() {
        for (public_url, secure) in [
            ("https://oracle.pushka.biz", true),
            ("http://poe2-oracle-main.lanes.internal", false),
            ("http://127.0.0.1:3000", false),
        ] {
            let (app, _dirs) = serving_pages_at(public_url.to_owned());
            let page = once(&app, Method::GET, "/", &[]).await;
            let cookies = set_cookies(&page);
            assert_eq!(cookies.len(), 1, "{public_url}");
            let attributes: Vec<&str> = cookies[0].split("; ").skip(1).collect();
            let mut expected = vec!["Max-Age=34214400", "Path=/", "HttpOnly", "SameSite=Lax"];
            expected.extend(secure.then_some("Secure"));
            assert_eq!(attributes, expected, "{public_url}");
        }
    }

    /// The rows of visitors today, by id.
    async fn visitors_today(app: &App) -> Vec<(String, SiteDay)> {
        let now = moscow::now();
        app.store
            .hash(&Kind::Site.key(Day::of(now)), now)
            .await
            .unwrap()
            .into_iter()
            .map(|(id, row)| (id, serde_json::from_str(&row).unwrap()))
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn each_visitors_day_is_one_row_of_pages_source_language_and_whether_they_are_new() {
        let (app, _dirs) = serving_pages();
        // A visitor from Reddit: an English page, then a Russian one reached by a tagged link and
        // the Russian book, now with the cookie; the book's frame, a stylesheet and a missing page
        // add nothing.
        let reddit = ("referer", "https://www.reddit.com/r/pathofexile2/");
        let first = once(&app, Method::GET, "/index.html", &[reddit]).await;
        let id = given_id(&set_cookies(&first)[0]).to_owned();
        let mine = format!("oracle_visitor={id}");
        let mine = ("cookie", mine.as_str());
        for path in [
            "/ru/?from=youtube",
            "/guide/ru/",
            "/guide/en/toc.html",
            "/ui/base.css",
            "/missing.html",
        ] {
            once(&app, Method::GET, path, &[mine]).await;
        }
        // Others: a link tagged for the forum; the service's own page as the referrer; a search; a
        // site that is none of the list; no referrer at all.
        for (headers, source) in [
            (vec![("referer", "https://www.google.com/")], "search"),
            (vec![("referer", "https://poe2db.tw/")], "other"),
            (vec![("referer", "https://oracle.pushka.biz/ru/")], "direct"),
            (vec![], "direct"),
        ] {
            let page = once(&app, Method::GET, "/", &headers).await;
            let id = given_id(&set_cookies(&page)[0]).to_owned();
            tokio::time::sleep(Duration::from_millis(1)).await;
            let rows = visitors_today(&app).await;
            let row = &rows.iter().find(|(row_id, _)| *row_id == id).unwrap().1;
            assert_eq!(
                (row.pages, row.source.as_str(), row.new),
                (1, source, true),
                "{headers:?}"
            );
        }
        let tagged = once(&app, Method::GET, "/?from=forum", &[reddit]).await;
        let forum = given_id(&set_cookies(&tagged)[0]).to_owned();
        tokio::time::sleep(Duration::from_millis(1)).await;
        let rows = visitors_today(&app).await;
        assert_eq!(rows.len(), 6);
        let row = |id: &str| {
            rows.iter()
                .find(|(row_id, _)| row_id == id)
                .unwrap()
                .1
                .clone()
        };
        assert_eq!(
            row(&id),
            SiteDay {
                pages: 3,
                source: "reddit".to_owned(),
                lang: "ru".to_owned(),
                downloaded: false,
                new: true,
            }
        );
        // A link's tag beats the referrer.
        assert_eq!(row(&forum).source, "forum");
        // The aggregate counters still count what they counted: every page, and the visitors by
        // address and browser, the tag's visit.
        let now = moscow::now();
        let today = snapshots(&app.store, &[Day::of(now)], now)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(today.get("page_view"), 8);
        assert_eq!(today.get("visit_forum"), 1);
        assert_eq!(today.get("visit_youtube"), 1);
    }

    #[test]
    fn a_page_is_in_the_language_of_its_directory_or_book() {
        for (path, language) in [
            ("/", Language::En),
            ("/index.html", Language::En),
            ("/report.html", Language::En),
            ("/ru/", Language::Ru),
            ("/ru/index.html", Language::Ru),
            ("/ru/report.html", Language::Ru),
            ("/guide/en/", Language::En),
            ("/guide/en/usage/settings.html", Language::En),
            ("/guide/ru/", Language::Ru),
            ("/guide/ru/usage/settings.html", Language::Ru),
            // Only the two directories are Russian: a name that starts like one is not.
            ("/rus/", Language::En),
            ("/russia.html", Language::En),
            ("/guide/ruby/", Language::En),
        ] {
            assert_eq!(page_language(path), language, "{path}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_owner_and_a_bot_load_pages_that_count_for_no_visitor_and_set_no_cookie() {
        let (app, _dirs) = serving_pages();
        assert!(owners::set(&app.store, &["203.0.113.7".to_owned()], moscow::now()).await);
        let owner = once(
            &app,
            Method::GET,
            "/",
            &[("x-forwarded-for", "203.0.113.7")],
        )
        .await;
        assert_eq!(owner.status(), StatusCode::OK);
        let crawler = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";
        for agent in [crawler, "curl/8.5.0"] {
            let bot = once(
                &app,
                Method::GET,
                "/ru/?from=reddit",
                &[("user-agent", agent)],
            )
            .await;
            assert_eq!(bot.status(), StatusCode::OK);
            assert!(set_cookies(&bot).is_empty(), "{agent}");
        }
        // No User-Agent at all is a bot's too.
        let bare = Request::get("/").body(Body::empty()).unwrap();
        assert!(set_cookies(&serve(State(app.clone()), bare).await).is_empty());
        tokio::time::sleep(Duration::from_millis(1)).await;
        let now = moscow::now();
        let today = snapshots(&app.store, &[Day::of(now)], now)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(today.get("owner_request"), 1);
        assert_eq!(today.get("bot_page_view"), 3);
        for (name, count) in today.with("") {
            assert!(
                matches!(name, "owner_request" | "bot_page_view") || count == 0,
                "{name}: {count}"
            );
        }
        assert!(visitors_today(&app).await.is_empty());
    }
}
