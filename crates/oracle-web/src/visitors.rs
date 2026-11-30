//! The site's visitors: a first-party cookie that holds a random id, and where each visitor came
//! from.
//!
//! A page of the site that a person loads (not a crawler: [`crate::bots`]) carries the visitor
//! cookie. A request without it, or with one that isn't an id, gets a fresh id, 128 random bits as
//! 32 hex digits, in a `Set-Cookie`: for [`COOKIE_MAX_AGE_SECS`] -- about 13 months -- on the whole
//! site, for the site's own requests only (`SameSite=Lax`), unreadable to scripts (`HttpOnly`) and,
//! when the service is served over https, https only (`Secure`). The id is the key of the
//! visitor's rows ([`crate::rows::SiteDay`]): one per day, which says how many pages they loaded,
//! where they came from, in which language and whether they took the installer. The id is kept as
//! the browser sends it back, in the rows, for as long as they live; it names nobody, and a
//! visitor who clears their cookies is a new one.
//!
//! The salted hashes of address and User-Agent that count the day's different visitors
//! ([`crate::distinct`]) run on as they did.

use axum::http::{HeaderMap, HeaderValue, header};

use crate::referrers::{Group, authority_host, host_of};
use crate::site::name_value;
use crate::stats::Source;

/// The name of the visitor cookie.
pub const COOKIE: &str = "oracle_visitor";
/// How long the browser keeps it: 396 days, about 13 months. Browsers cap a cookie's life at 400.
pub const COOKIE_MAX_AGE_SECS: u64 = 34_214_400;

/// Whether `text` is a visitor id: 32 lowercase hex digits.
pub fn is_id(text: &[u8]) -> bool {
    text.len() == 32
        && text
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The id in the request's visitor cookie; `None` when it carries none, or one that is no id. A
/// cookie another page set may hold anything: the headers are read as bytes, and a cookie of
/// another name, or of this name with a value that isn't an id, hides no other.
pub fn cookie_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .flat_map(|cookies| cookies.as_bytes().split(|&byte| byte == b';'))
        .filter_map(name_value)
        .find_map(|(name, value)| {
            (name == COOKIE.as_bytes() && is_id(value))
                .then(|| String::from_utf8_lossy(value).into_owned())
        })
}

/// A new visitor id: 128 random bits as 32 hex digits. `None` when the system has no random
/// source; the visitor then has no id, and no row.
pub fn new_id() -> Option<String> {
    let mut bits = [0u8; 16];
    getrandom::fill(&mut bits).ok()?;
    Some(bits.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What the service knows of its own address: whether it is served over https, for the cookie, and
/// its host, which is no way in.
pub struct Origin {
    secure: bool,
    host: Option<String>,
}

impl Origin {
    /// The origin of the service whose address is `public_url` (`PUBLIC_URL`). The pod itself
    /// speaks plain http behind the gateway, so https is a matter of the address it is told.
    pub fn of(public_url: &str) -> Origin {
        Origin {
            secure: public_url.starts_with("https://"),
            host: host_of(public_url).map(str::to_ascii_lowercase),
        }
    }

    /// The `Set-Cookie` that gives a visitor the id `id`.
    pub fn cookie(&self, id: &str) -> HeaderValue {
        let secure = if self.secure { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{COOKIE}={id}; Max-Age={COOKIE_MAX_AGE_SECS}; Path=/; HttpOnly; SameSite=Lax{secure}"
        ))
        .expect("a cookie of hex digits and fixed words is a header value")
    }

    /// Where the visitor of a request with this `query` and these `headers` came from, as their
    /// row's `source` says: the landing tag of the link, when it is one of [`Source`]'s; else the
    /// group of the site named in `Referer`; else `direct`. The service's own host is no site: the
    /// one the address says (`PUBLIC_URL`) and the one the request was sent to (`Host`).
    pub fn source(&self, query: Option<&str>, headers: &HeaderMap) -> &'static str {
        if let Some(tag) = query.and_then(Source::in_query) {
            return tag.tag();
        }
        let referer = headers
            .get(header::REFERER)
            .and_then(|referer| referer.to_str().ok());
        let asked = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .and_then(authority_host)
            .map(str::to_ascii_lowercase);
        let own: Vec<&str> = self
            .host
            .as_deref()
            .into_iter()
            .chain(asked.as_deref())
            .collect();
        referer
            .and_then(|referer| Group::of(referer, &own))
            .map_or("direct", Group::name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(
                header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_bytes(value.as_bytes()).unwrap(),
            );
        }
        headers
    }

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn an_id_is_32_lowercase_hex_digits() {
        assert!(is_id(ID.as_bytes()));
        for not in [
            "",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdeg0123456789abcdef",
            "0123456789abcdef0123456789abcde-",
            "0123456789abcdef 123456789abcdef",
        ] {
            assert!(!is_id(not.as_bytes()), "{not:?}");
        }
    }

    #[test]
    fn the_cookie_is_found_among_others_and_only_when_it_holds_an_id() {
        for pairs in [
            &[("cookie", "oracle_visitor=0123456789abcdef0123456789abcdef")][..],
            &[(
                "cookie",
                "lang=ru; oracle_visitor=0123456789abcdef0123456789abcdef; a=b",
            )],
            &[
                ("cookie", "lang=ru"),
                (
                    "cookie",
                    " oracle_visitor = 0123456789abcdef0123456789abcdef ",
                ),
            ],
            &[(
                "cookie",
                "oracle_visitor=nonsense; oracle_visitor=0123456789abcdef0123456789abcdef",
            )],
        ] {
            assert_eq!(cookie_id(&headers(pairs)).as_deref(), Some(ID), "{pairs:?}");
        }
        for pairs in [
            &[][..],
            &[("cookie", "lang=ru")],
            &[("cookie", "oracle_visitor=")],
            &[("cookie", "oracle_visitor=0123456789ABCDEF0123456789ABCDEF")],
            &[("cookie", "oracle_visitor=short")],
            &[("cookie", "xoracle_visitor=0123456789abcdef0123456789abcdef")],
            &[("cookie", "visitor=0123456789abcdef0123456789abcdef")],
        ] {
            assert_eq!(cookie_id(&headers(pairs)), None, "{pairs:?}");
        }
        // A cookie another page set that is no text hides nothing.
        let mut raw = HeaderMap::new();
        raw.append(
            header::COOKIE,
            HeaderValue::from_bytes(b"\xff\xfe=1; oracle_visitor=0123456789abcdef0123456789abcdef")
                .unwrap(),
        );
        assert_eq!(cookie_id(&raw).as_deref(), Some(ID));
    }

    #[test]
    fn a_new_id_is_random_and_an_id() {
        let ids: std::collections::HashSet<String> = (0..64).map(|_| new_id().unwrap()).collect();
        assert_eq!(ids.len(), 64);
        assert!(ids.iter().all(|id| is_id(id.as_bytes())));
    }

    #[test]
    fn the_cookie_lasts_13_months_and_is_secure_only_on_https() {
        let https = Origin::of("https://oracle.pushka.biz");
        assert_eq!(
            https.cookie(ID),
            "oracle_visitor=0123456789abcdef0123456789abcdef; Max-Age=34214400; Path=/; HttpOnly; SameSite=Lax; Secure"
        );
        let http = Origin::of("http://poe2-oracle-main.lanes.internal");
        assert_eq!(
            http.cookie(ID),
            "oracle_visitor=0123456789abcdef0123456789abcdef; Max-Age=34214400; Path=/; HttpOnly; SameSite=Lax"
        );
        assert_eq!(COOKIE_MAX_AGE_SECS, 396 * 24 * 3600);
    }

    #[test]
    fn a_visitors_source_is_the_tag_of_their_link_else_the_site_that_sent_them_else_direct() {
        let origin = Origin::of("https://oracle.pushka.biz");
        let source =
            |query: Option<&str>, pairs: &[(&str, &str)]| origin.source(query, &headers(pairs));
        let reddit = ("referer", "https://www.reddit.com/");
        let google = ("referer", "https://www.google.com/");
        // The tag of the link comes first, a tag nobody published counts for nothing, and the
        // site comes next.
        assert_eq!(source(Some("from=youtube"), &[reddit]), "youtube");
        assert_eq!(source(Some("from=forum"), &[]), "forum");
        assert_eq!(source(Some("x=1&from=creators"), &[google]), "creators");
        assert_eq!(source(Some("from=evil"), &[reddit]), "reddit");
        assert_eq!(source(Some("from=evil"), &[]), "direct");
        assert_eq!(source(None, &[google]), "search");
        assert_eq!(source(None, &[("referer", "https://poe2db.tw/")]), "other");
        assert_eq!(source(None, &[]), "direct");
        assert_eq!(source(Some("page=2"), &[]), "direct");
        // The service's own pages are no source: by its address, and by the host it was asked as.
        let own = ("referer", "https://oracle.pushka.biz/ru/");
        assert_eq!(source(None, &[own]), "direct");
        let lane = Origin::of("http://lane.internal");
        assert_eq!(
            lane.source(
                None,
                &headers(&[
                    ("referer", "http://127.0.0.1:3000/guide/en/"),
                    ("host", "127.0.0.1:3000"),
                ])
            ),
            "direct"
        );
        assert_eq!(
            lane.source(None, &headers(&[("referer", "http://127.0.0.1:3000/")])),
            "other",
            "a host the service doesn't know as its own"
        );
    }
}
