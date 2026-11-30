//! The service end to end: [`oracle_web::serve`] on a real socket, with GitHub and Telegram played
//! by servers on 127.0.0.1 that record every request they get.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use oracle_protocol::{
    AppContext, Day, MAX_BODY_BYTES, MAX_USAGE_BODY_BYTES, Release, Report, ReportItem, ReportKind,
    ReportSource,
};
use oracle_web::{Config, REPORTS_AT_ONCE, STREAMS_PER_CLIENT};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TOKEN: &str = "github-test-token";
const BOT: &str = "123:bot-test-token";
const INSTALLER: &[u8] = b"MZ\x90\x00 the installer's bytes";
const SUMS: &[u8] = b"0123abcd  PoE2-Oracle-Setup-0.1.0.exe\n";
const DATA_PACK: &[u8] = b"PK\x03\x04 the data pack's bytes";
const DATA_SUMS: &[u8] = b"4567cdef  PoE2-Oracle-Data-2026092601.zip\n";
/// Where the GitHub stand-in lists the releases: the only page there is.
const LISTING: &str = "/repos/mttzzz/poe2-oracle/releases?per_page=100&page=1";

/// A request a stand-in got.
#[derive(Clone, Debug)]
struct Seen {
    method: Method,
    path: String,
    headers: HeaderMap,
    body: Bytes,
}

#[derive(Clone)]
struct StandIn {
    seen: Arc<Mutex<Vec<Seen>>>,
    down: bool,
}

impl StandIn {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().clone()
    }

    fn requests_to(&self, method: Method, path: &str) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|seen| seen.method == method && seen.path == path)
            .collect()
    }
}

/// Serves a stand-in's `router` on 127.0.0.1, answering its base URL.
async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    format!("http://{address}")
}

/// What answers a stand-in's requests.
trait Answer: Fn(&Seen) -> Response + Clone + Send + Sync + 'static {}

impl<F: Fn(&Seen) -> Response + Clone + Send + Sync + 'static> Answer for F {}

async fn stand_in(down: bool, answer: impl Answer) -> (String, StandIn) {
    let stand_in = StandIn {
        seen: Arc::default(),
        down,
    };
    let recorder = stand_in.clone();
    let router = Router::new().fallback(move |request: Request| {
        let recorder = recorder.clone();
        let answer = answer.clone();
        async move {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let seen = Seen {
                method: parts.method,
                path: parts.uri.to_string(),
                headers: parts.headers,
                body,
            };
            recorder.seen.lock().push(seen.clone());
            if recorder.down {
                return (StatusCode::INTERNAL_SERVER_ERROR, "down").into_response();
            }
            answer(&seen)
        }
    });
    (serve(router).await, stand_in)
}

/// The repository's releases, newest first, as the GitHub stand-in lists them.
type Releases = Arc<Mutex<Vec<Value>>>;

/// A published release tagged `tag` with the files `assets` (id, name, bytes).
fn published(tag: &str, assets: &[(u64, &str, &[u8])]) -> Value {
    let assets: Vec<Value> = assets
        .iter()
        .map(|(id, name, bytes)| {
            json!({ "id": id, "name": name, "size": bytes.len(), "state": "uploaded" })
        })
        .collect();
    json!({
        "tag_name": tag,
        "html_url": format!("https://github.com/mttzzz/poe2-oracle/releases/tag/{tag}"),
        "draft": false,
        "prerelease": false,
        "assets": assets,
    })
}

/// The releases the GitHub stand-in starts with: the app's v0.1.0, a data pack published after
/// it, and two releases the service must pass over -- a draft and a prerelease, both newer.
fn first_releases() -> Vec<Value> {
    let mut draft = published("v0.2.0", &[(5, "PoE2-Oracle-Setup-0.2.0.exe", INSTALLER)]);
    draft["draft"] = json!(true);
    let mut prerelease = published("v0.3.0-rc.1", &[]);
    prerelease["prerelease"] = json!(true);
    vec![
        draft,
        prerelease,
        published(
            "data-2026092601",
            &[
                (11, "PoE2-Oracle-Data-2026092601.zip", DATA_PACK),
                (12, "SHA256SUMS", DATA_SUMS),
            ],
        ),
        published(
            "v0.1.0",
            &[
                (1, "PoE2-Oracle-Setup-0.1.0.exe", INSTALLER),
                (2, "SHA256SUMS", SUMS),
            ],
        ),
    ]
}

/// The bytes of the release file `id`, as GitHub's storage holds them.
fn stored(id: &str) -> Option<&'static [u8]> {
    match id {
        "1" => Some(INSTALLER),
        "2" => Some(SUMS),
        "11" => Some(DATA_PACK),
        "12" => Some(DATA_SUMS),
        _ => None,
    }
}

/// GitHub as the service calls it, for the token [`TOKEN`] only: labels and issues in whichever
/// repository a call names, as in each one the token covers, and `releases` in mttzzz/poe2-oracle.
fn github(releases: Releases) -> impl Answer {
    move |seen: &Seen| {
        if seen
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            != Some(&format!("Bearer {TOKEN}"))
            && !seen.path.starts_with("/storage/")
        {
            return (
                StatusCode::UNAUTHORIZED,
                axum::Json(json!({ "message": "Bad credentials" })),
            )
                .into_response();
        }
        let json = |status: StatusCode, value: Value| (status, axum::Json(value)).into_response();
        // `owner/name` and the call under it.
        let (repo, call) = seen
            .path
            .strip_prefix("/repos/")
            .and_then(|path| {
                let owner = path.find('/')?;
                let name = owner + 1 + path[owner + 1..].find('/')?;
                Some((&path[..name], &path[name + 1..]))
            })
            .unwrap_or_default();
        let file = seen
            .path
            .strip_prefix("/repos/mttzzz/poe2-oracle/releases/assets/")
            .filter(|id| stored(id).is_some());
        match (seen.method.as_str(), seen.path.as_str(), file) {
            ("GET", _, _) if call == "labels?per_page=100" => json(
                StatusCode::OK,
                json!([{ "name": "bug" }, { "name": "enhancement" }]),
            ),
            ("POST", _, _) if call == "labels" => json(StatusCode::CREATED, json!({})),
            ("POST", _, _) if call == "issues" => json(
                StatusCode::CREATED,
                json!({ "number": 42, "html_url": format!("https://github.com/{repo}/issues/42") }),
            ),
            ("PUT", _, _) if call.starts_with("contents/") => json(
                StatusCode::CREATED,
                json!({
                    "content": {
                        "html_url": format!(
                            "https://github.com/{repo}/blob/main/{}",
                            &call["contents/".len()..]
                        )
                    }
                }),
            ),
            ("POST", _, _) if call.starts_with("issues/") && call.ends_with("/comments") => {
                json(StatusCode::CREATED, json!({ "id": 1 }))
            }
            // The list, with a validator: asked with it and unchanged, it's a bare 304.
            ("GET", LISTING, _) => {
                let body = serde_json::to_vec(&*releases.lock()).unwrap();
                let mut hasher = DefaultHasher::new();
                body.hash(&mut hasher);
                let etag = format!("W/\"{:x}\"", hasher.finish());
                if seen
                    .headers
                    .get(header::IF_NONE_MATCH)
                    .is_some_and(|tag| tag == etag.as_str())
                {
                    return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag)]).into_response();
                }
                (
                    [
                        (header::CONTENT_TYPE, "application/json".to_owned()),
                        (header::ETAG, etag),
                    ],
                    body,
                )
                    .into_response()
            }
            // A file: GitHub sends the octet-stream request on to its storage.
            ("GET", _, Some(id)) => {
                if seen
                    .headers
                    .get(header::ACCEPT)
                    .map(|value| value.as_bytes())
                    != Some(b"application/octet-stream")
                {
                    return json(
                        StatusCode::OK,
                        json!({ "id": 1, "name": "metadata, not the file" }),
                    );
                }
                (
                    StatusCode::FOUND,
                    [(header::LOCATION, format!("/storage/{id}"))],
                )
                    .into_response()
            }
            ("GET", path, None) => match path.strip_prefix("/storage/").and_then(stored) {
                Some(bytes) => bytes.into_response(),
                None => json(StatusCode::NOT_FOUND, json!({ "message": "Not Found" })),
            },
            _ => json(StatusCode::NOT_FOUND, json!({ "message": "Not Found" })),
        }
    }
}

/// Telegram's Bot API for the bot [`BOT`]: the two methods the service may call.
fn telegram(seen: &Seen) -> Response {
    let answer = match seen.path.strip_prefix(&format!("/bot{BOT}/")) {
        Some("sendMessage") => json!({ "ok": true, "result": { "message_id": 7 } }),
        Some("sendDocument") => json!({ "ok": true, "result": { "message_id": 8 } }),
        _ => json!({ "ok": false, "error_code": 404, "description": "Not Found" }),
    };
    axum::Json(answer).into_response()
}

/// Telegram refusing a call for flooding, asking for a `wait` of that many seconds.
fn flooded(wait: u64) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        axum::Json(json!({
            "ok": false,
            "error_code": 429,
            "description": format!("Too Many Requests: retry after {wait}"),
            "parameters": { "retry_after": wait },
        })),
    )
        .into_response()
}

struct Service {
    url: String,
    github: StandIn,
    telegram: StandIn,
    /// What the GitHub stand-in lists: change it, and the service sees it at its next listing.
    releases: Releases,
    http: reqwest::Client,
    /// Sent, or dropped with the service: SIGTERM's withdrawal is over, and the service stops.
    stop: Option<oneshot::Sender<()>>,
    /// The service, running until it has stopped.
    running: JoinHandle<()>,
    _dirs: [tempfile::TempDir; 3],
}

/// The service with GitHub and Telegram stood in for (each up or down), or with neither
/// configured: a dry run.
async fn start(github_down: bool, telegram_down: bool, dry: bool) -> Service {
    launch(github_down, telegram_down, dry, telegram, |_| {}).await
}

/// [`start`] with Telegram answering as `telegram_answers`.
async fn start_with(
    github_down: bool,
    telegram_down: bool,
    dry: bool,
    telegram_answers: impl Answer,
) -> Service {
    launch(github_down, telegram_down, dry, telegram_answers, |_| {}).await
}

/// The service with GitHub and Telegram up, its configuration changed by `tune`.
async fn start_tuned(tune: impl FnOnce(&mut Config)) -> Service {
    launch(false, false, false, telegram, tune).await
}

async fn launch(
    github_down: bool,
    telegram_down: bool,
    dry: bool,
    telegram_answers: impl Answer,
    tune: impl FnOnce(&mut Config),
) -> Service {
    let releases: Releases = Arc::new(Mutex::new(first_releases()));
    let (github_url, github) = stand_in(github_down, github(releases.clone())).await;
    let (telegram_url, telegram) = stand_in(telegram_down, telegram_answers).await;
    let dirs = [
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    ];
    site(dirs[0].path(), dirs[1].path(), dirs[2].path());
    let mut config = Config {
        public_url: "https://oracle.example".to_owned(),
        site_dir: dirs[0].path().to_owned(),
        guide_dir: dirs[1].path().to_owned(),
        images_dir: dirs[2].path().to_owned(),
        github_token: (!dry).then(|| TOKEN.to_owned()),
        telegram_token: (!dry).then(|| BOT.to_owned()),
        telegram_chat_id: (!dry).then(|| "1001".to_owned()),
        github_api: github_url,
        telegram_api: telegram_url,
        ..Config::default()
    };
    tune(&mut config);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    let running = tokio::spawn(async move {
        let stopped = async {
            let _ = stopped.await;
        };
        oracle_web::serve(listener, config, stopped).await.unwrap();
    });
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    Service {
        url,
        github,
        telegram,
        releases,
        http,
        stop: Some(stop),
        running,
        _dirs: dirs,
    }
}

fn site(site: &Path, guide: &Path, images: &Path) {
    let page = |text: &str| {
        format!(
            "<!doctype html><html><body><p>{text}</p>{}</body></html>",
            " ".repeat(200)
        )
    };
    std::fs::create_dir_all(site.join("ru")).unwrap();
    std::fs::create_dir_all(site.join("ui")).unwrap();
    std::fs::write(site.join("index.html"), page("english")).unwrap();
    std::fs::write(site.join("ru/index.html"), page("русский")).unwrap();
    std::fs::write(site.join("404.html"), page("not here")).unwrap();
    std::fs::write(site.join("ui/panel.js"), "export const panel = 1;").unwrap();
    std::fs::write(site.join("LICENSE-MIT.txt"), "MIT License").unwrap();
    // The guide's two books; only the Russian one has its own 404 page here.
    std::fs::create_dir_all(guide.join("en")).unwrap();
    std::fs::create_dir_all(guide.join("ru")).unwrap();
    std::fs::write(guide.join("en/index.html"), page("the guide")).unwrap();
    std::fs::write(guide.join("ru/index.html"), page("руководство")).unwrap();
    std::fs::write(guide.join("ru/404.html"), page("нет такой страницы")).unwrap();
    std::fs::write(images.join("panel.png"), b"\x89PNG not really").unwrap();
}

fn app_report(kind: ReportKind, text: &str) -> Report {
    Report {
        kind,
        source: ReportSource::App,
        text: text.to_owned(),
        contact: Some("tg @player".to_owned()),
        app: Some(AppContext {
            version: "0.1.0".to_owned(),
            interface_language: "ru".to_owned(),
            client_language: Some("en".to_owned()),
            windows: Some("Windows 11 Pro 24H2 (26100.4061)".to_owned()),
            league: Some("Forbidden Rites".to_owned()),
            ui_scale: Some(1.0),
        }),
        item: None,
        crash: None,
        diagnostics: None,
        website: String::new(),
    }
}

fn site_report(text: &str) -> Report {
    Report {
        source: ReportSource::Site,
        app: None,
        contact: None,
        ..app_report(ReportKind::Idea, text)
    }
}

impl Service {
    async fn post(&self, report: &Report, client: &str) -> reqwest::Response {
        self.http
            .post(format!("{}/api/v1/reports", self.url))
            .header("x-forwarded-for", format!("10.9.9.9, {client}"))
            .json(report)
            .send()
            .await
            .unwrap()
    }

    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> reqwest::Response {
        let mut request = self.http.get(format!("{}{path}", self.url));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.send().await.unwrap()
    }

    /// An event stream opened from `client`, as a browser that takes compressed answers asks.
    async fn events(&self, client: &str) -> reqwest::Response {
        self.get(
            "/api/v1/events",
            &[("x-forwarded-for", client), ("accept-encoding", "gzip, br")],
        )
        .await
    }

    /// Tells the service SIGTERM's withdrawal is over: it stops taking connections.
    fn stop(&mut self) {
        self.stop.take().unwrap().send(()).unwrap();
    }
}

/// An event stream's body, block by block.
struct Events {
    stream: reqwest::Response,
    read: String,
}

impl Events {
    fn of(stream: reqwest::Response) -> Events {
        assert_eq!(stream.status(), StatusCode::OK);
        Events {
            stream,
            read: String::new(),
        }
    }

    /// The next event or comment the service writes, without its blank line; `None` once the
    /// stream has ended.
    async fn next(&mut self) -> Option<String> {
        loop {
            if let Some(end) = self.read.find("\n\n") {
                let block = self.read[..end].to_owned();
                self.read.drain(..end + 2);
                return Some(block);
            }
            let chunk = tokio::time::timeout(Duration::from_secs(10), self.stream.chunk())
                .await
                .expect("the service writes within 10 s")
                .unwrap()?;
            self.read.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }
}

/// The `versions` event announcing `app` and `data`, the first of a stream with its `retry`.
fn versions(first: bool, app: Option<&str>, data: Option<u64>) -> String {
    let retry = if first { "retry: 15000\n" } else { "" };
    let data = json!({ "app": app, "data": data });
    format!("event: versions\n{retry}data: {data}")
}

/// The one event of a stream the service has no place for: the `versions` event announcing `app`
/// and `data`, with a `retry` of a minute.
fn refusal(app: Option<&str>, data: Option<u64>) -> String {
    let data = json!({ "app": app, "data": data });
    format!("event: versions\nretry: 60000\ndata: {data}")
}

/// Waits until GitHub has been asked for the releases `count` times.
async fn listed(github: &StandIn, count: usize) {
    for _ in 0..500 {
        if github.requests_to(Method::GET, LISTING).len() >= count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("GitHub wasn't asked for the releases {count} times");
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// What follows `head` in a multipart form `body`, up to its part's end.
fn form_part<'a>(body: &'a [u8], head: &str) -> &'a [u8] {
    let start = find(body, head.as_bytes()).unwrap_or_else(|| panic!("no {head:?} in the form"));
    let start = start + find(&body[start..], b"\r\n\r\n").expect("a part's head ends") + 4;
    let end = start + find(&body[start..], b"\r\n--").expect("a part ends");
    &body[start..end]
}

/// The text field `name` of a multipart form `body`.
fn form_text(body: &[u8], name: &str) -> String {
    String::from_utf8(form_part(body, &format!("name=\"{name}\"\r\n")).to_vec()).unwrap()
}

/// The messages (no file) `telegram` was sent, once there are `count`.
async fn messages(telegram: &StandIn, count: usize) -> Vec<Seen> {
    let path = format!("/bot{BOT}/sendMessage");
    for _ in 0..500 {
        let sent = telegram.requests_to(Method::POST, &path);
        if sent.len() >= count {
            return sent;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    telegram.requests_to(Method::POST, &path)
}

/// Polls `f` until it yields a value, every 10 ms for up to 5 s.
async fn eventually<T>(mut f: impl FnMut() -> Option<T>) -> T {
    for _ in 0..500 {
        if let Some(value) = f() {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the condition never held");
}

/// A connection to the service that has sent the head of a report -- `length` bytes of JSON from
/// `client` -- and waits to be told to send the body (`Expect: 100-continue`): the service says
/// `100 Continue` once it reads the body, or refuses it unread. What it said comes along.
async fn upload_head(service: &Service, length: usize, client: &str) -> (TcpStream, String) {
    let address = service.url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST /api/v1/reports HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\nExpect: 100-continue\r\nX-Forwarded-For: {client}\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let said = read_answer(&mut stream).await;
    (stream, said)
}

/// What the service wrote to `stream` next.
async fn read_answer(stream: &mut TcpStream) -> String {
    let mut answer = vec![0; 4096];
    let read = stream.read(&mut answer).await.unwrap();
    String::from_utf8_lossy(&answer[..read]).into_owned()
}

#[tokio::test]
async fn a_report_with_files_puts_them_in_github_and_sends_a_message() {
    let service = start(false, false, false).await;
    let mut report = app_report(ReportKind::Item, "Цена странная\nвторая строка");
    report.item = Some(ReportItem {
        name: "Жуть шлема".to_owned(),
        text: "Item Class: Helmets\r\nRarity: Rare".to_owned(),
    });
    report.diagnostics = Some(b"PK\x03\x04 a diagnostics zip".to_vec());
    let response = service.post(&report, "203.0.113.1").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.json::<Value>().await.unwrap(), json!({ "id": 42 }));

    // The missing labels were created once, then the issue opened with both; its footer sends the
    // reader to the attachment, not to Telegram.
    let created: Vec<Value> = service
        .github
        .requests_to(Method::POST, "/repos/mttzzz/poe2-oracle/labels")
        .iter()
        .map(|seen| serde_json::from_slice(&seen.body).unwrap())
        .collect();
    assert_eq!(created.len(), 2);
    assert_eq!(created[0]["name"], "item");
    assert_eq!(created[1]["name"], "from-app");
    let issues = service
        .github
        .requests_to(Method::POST, "/repos/mttzzz/poe2-oracle/issues");
    assert_eq!(issues.len(), 1);
    let issue: Value = serde_json::from_slice(&issues[0].body).unwrap();
    assert_eq!(issue["title"], "[Предмет] Жуть шлема");
    assert_eq!(issue["labels"], json!(["item", "from-app"]));
    let body = issue["body"].as_str().unwrap();
    assert!(
        body.contains("```text\nЦена странная\nвторая строка\n```"),
        "{body}"
    );
    assert!(
        body.contains("```text\nItem Class: Helmets\nRarity: Rare\n```"),
        "{body}"
    );
    assert!(
        body.contains("Диагностика (zip, 22 Б) — во вложении к отчёту"),
        "{body}"
    );

    // The files are committed under reports/42/, each as it came, and linked in one comment.
    let comment: Seen = eventually(|| {
        service
            .github
            .requests_to(Method::POST, "/repos/mttzzz/poe2-oracle/issues/42/comments")
            .into_iter()
            .next()
    })
    .await;
    let committed = |name: &str| -> Vec<u8> {
        let put = service
            .github
            .requests_to(
                Method::PUT,
                &format!("/repos/mttzzz/poe2-oracle/contents/reports/42/{name}"),
            )
            .pop()
            .unwrap_or_else(|| panic!("{name} wasn't committed"));
        let json: Value = serde_json::from_slice(&put.body).unwrap();
        STANDARD.decode(json["content"].as_str().unwrap()).unwrap()
    };
    assert_eq!(
        committed("diagnostics-42.zip"),
        b"PK\x03\x04 a diagnostics zip"
    );
    assert_eq!(
        committed("item-42.txt"),
        b"Item Class: Helmets\r\nRarity: Rare"
    );
    let comment_json: Value = serde_json::from_slice(&comment.body).unwrap();
    let comment_text = comment_json["body"].as_str().unwrap();
    for part in [
        "[diagnostics-42.zip](https://github.com/mttzzz/poe2-oracle/blob/main/reports/42/diagnostics-42.zip)",
        "диагностика, 22 Б",
        "[item-42.txt](https://github.com/mttzzz/poe2-oracle/blob/main/reports/42/item-42.txt)",
        "текст предмета",
    ] {
        assert!(
            comment_text.contains(part),
            "no {part:?} in\n{comment_text}"
        );
    }

    // Telegram: one message, no file; it links the issue and carries no file line.
    let posts = messages(&service.telegram, 1).await;
    assert_eq!(posts.len(), 1);
    assert!(
        service
            .telegram
            .requests_to(Method::POST, &format!("/bot{BOT}/sendDocument"))
            .is_empty(),
        "nothing goes to Telegram as a file"
    );
    let message: Value = serde_json::from_slice(&posts[0].body).unwrap();
    let text = message["text"].as_str().unwrap();
    assert!(
        text.starts_with(
            "💎 <b>Предмет</b> · из программы\n#42 · v0.1.0 · интерфейс ru, клиент en\n"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "<a href=\"https://github.com/mttzzz/poe2-oracle/issues/42\">Issue #42 на GitHub</a>"
        ),
        "{text}"
    );
    assert!(!text.contains("📎"), "no file line: {text}");
}

#[tokio::test]
async fn a_report_is_filed_in_the_reports_repository_or_else_in_github_repo() {
    for (reports_repo, filed_in) in [
        (
            Some("mttzzz/poe2-oracle-reports"),
            "mttzzz/poe2-oracle-reports",
        ),
        (None, "mttzzz/poe2-oracle"),
    ] {
        let service = start_tuned(|config| {
            config.github_reports_repo = reports_repo.map(str::to_owned);
        })
        .await;
        let response = service
            .post(
                &app_report(ReportKind::Bug, "Панель не открывается"),
                "203.0.113.4",
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "{reports_repo:?}");
        assert_eq!(response.json::<Value>().await.unwrap(), json!({ "id": 42 }));

        // The issue, and the labels it needed, in that repository, and nothing of the report in
        // any other.
        let issues = service
            .github
            .requests_to(Method::POST, &format!("/repos/{filed_in}/issues"));
        assert_eq!(issues.len(), 1, "{reports_repo:?}");
        let report_calls: Vec<String> = service
            .github
            .seen()
            .into_iter()
            .map(|seen| seen.path)
            .filter(|path| !path.starts_with("/repos/mttzzz/poe2-oracle/releases"))
            .collect();
        assert!(
            report_calls
                .iter()
                .all(|path| path.starts_with(&format!("/repos/{filed_in}/"))),
            "{reports_repo:?}: {report_calls:?}"
        );

        // The releases still come from GITHUB_REPO.
        let latest = service.get("/api/v1/releases/latest", &[]).await;
        assert_eq!(latest.status(), StatusCode::OK, "{reports_repo:?}");
        assert_eq!(latest.json::<Release>().await.unwrap().tag_name, "v0.1.0");
    }
}

#[tokio::test]
async fn github_down_still_takes_the_report_with_id_0() {
    let service = start(true, false, false).await;
    let response = service
        .post(
            &app_report(ReportKind::Bug, "Панель не открывается"),
            "203.0.113.2",
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.json::<Value>().await.unwrap(), json!({ "id": 0 }));
    // One post, which the sender waited on: the issue's body is its file, so nothing of the
    // report is lost.
    let telegram = service.telegram.seen();
    assert_eq!(telegram.len(), 1);
    assert!(telegram[0].path.ends_with("/sendDocument"));
    let caption = form_text(&telegram[0].body, "caption");
    assert!(
        caption.ends_with("📎 отчёт целиком\n⚠️ GitHub не принял отчёт: он целиком в файле"),
        "{caption}"
    );
    assert!(contains(&telegram[0].body, b".md\""));
    assert!(contains(
        &telegram[0].body,
        "- Лига: `Forbidden Rites`".as_bytes()
    ));
}

#[tokio::test]
async fn both_down_is_503() {
    let service = start(true, true, false).await;
    let response = service
        .post(&app_report(ReportKind::Idea, "Идея"), "203.0.113.3")
        .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response.json::<Value>().await.unwrap()["error"],
        "unavailable"
    );
}

#[tokio::test]
async fn a_post_telegram_refuses_is_tried_again_after_the_answer() {
    let mut report = app_report(ReportKind::Bug, "Панель не открывается");
    report.diagnostics = Some(b"PK\x03\x04 a diagnostics zip".to_vec());

    // The issue opens and the zip goes to GitHub; Telegram floods the notification once, and the
    // sender -- already answered -- gets it through on another try.
    let refused = Arc::new(AtomicBool::new(false));
    let service = start_with(false, false, false, move |seen: &Seen| {
        if seen.path.ends_with("/sendMessage") && !refused.swap(true, Ordering::SeqCst) {
            return flooded(0);
        }
        telegram(seen)
    })
    .await;
    let response = service.post(&report, "203.0.113.6").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.json::<Value>().await.unwrap(), json!({ "id": 42 }));
    let posts = messages(&service.telegram, 2).await;
    assert_eq!(posts.len(), 2, "tried again");
    let message: Value = serde_json::from_slice(&posts[1].body).unwrap();
    assert!(
        message["text"]
            .as_str()
            .unwrap()
            .starts_with("🐞 <b>Ошибка</b>"),
        "{message:?}"
    );
    // The diagnostics zip went to the repository, never to Telegram.
    let committed = service.github.requests_to(
        Method::PUT,
        "/repos/mttzzz/poe2-oracle/contents/reports/42/diagnostics-42.zip",
    );
    assert_eq!(committed.len(), 1);
    assert!(
        service
            .telegram
            .requests_to(Method::POST, &format!("/bot{BOT}/sendDocument"))
            .is_empty(),
        "no file to Telegram"
    );
}

#[tokio::test]
async fn reports_past_the_ones_being_read_wait_their_turn() {
    let service = start(false, false, true).await;
    let body = serde_json::to_vec(&site_report("идея")).unwrap();
    // Uploads that have sent their heads only: each holds its place once the service reads it.
    let mut uploads = Vec::new();
    for client in 0..REPORTS_AT_ONCE {
        let (upload, said) =
            upload_head(&service, body.len(), &format!("198.51.100.{client}")).await;
        assert!(said.starts_with("HTTP/1.1 100 Continue"), "{said}");
        uploads.push(upload);
    }
    // The next is refused before its body is read, and told when to come back.
    let (_, said) = upload_head(&service, body.len(), "203.0.113.8").await;
    assert!(said.starts_with("HTTP/1.1 503"), "{said}");
    assert!(
        said.to_ascii_lowercase().contains("\r\nretry-after: "),
        "{said}"
    );
    assert!(said.contains("\"error\":\"unavailable\""), "{said}");

    // One upload ends: its report is taken, and the next report gets its place.
    let mut done = uploads.pop().unwrap();
    done.write_all(&body).await.unwrap();
    let answer = read_answer(&mut done).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let next = service.post(&site_report("идея"), "203.0.113.8").await;
    assert_eq!(next.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_report_with_a_zip_keeps_its_place_until_the_zip_has_gone() {
    // The zips are committed to GitHub, then Telegram floods the notification and asks for two
    // seconds each time: every report with a zip stays with the service through the tries at it.
    let service = start_with(false, false, false, |seen: &Seen| {
        if seen.path.ends_with("/sendMessage") {
            return flooded(2);
        }
        telegram(seen)
    })
    .await;
    let mut report = app_report(ReportKind::Bug, "Панель не открывается");
    report.diagnostics = Some(b"PK\x03\x04 a diagnostics zip".to_vec());
    for client in 0..REPORTS_AT_ONCE {
        let response = service.post(&report, &format!("198.51.100.{client}")).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    // Their zips are still on their way: any next report is refused, even one without a zip.
    let refused = service.post(&site_report("идея"), "203.0.113.10").await;
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(refused.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(
        refused.json::<Value>().await.unwrap()["error"],
        "unavailable"
    );

    // Once Telegram's tries at a zip are over, its report's place is free again.
    let mut tries = 0;
    loop {
        let response = service.post(&site_report("идея"), "203.0.113.10").await;
        if response.status() == StatusCode::OK {
            break;
        }
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        tries += 1;
        assert!(tries < 200, "the places never came back");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_sender_over_every_limit_is_refused_before_its_body() {
    let service = start(false, false, true).await;
    for _ in 0..3 {
        let response = service.post(&site_report("идея"), "203.0.113.9").await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    // The site's limit alone leaves the app's open: the body is read.
    let (_, said) = upload_head(&service, 100, "203.0.113.9").await;
    assert!(said.starts_with("HTTP/1.1 100 Continue"), "{said}");
    for _ in 0..5 {
        let response = service
            .post(&app_report(ReportKind::Bug, "ошибка"), "203.0.113.9")
            .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    // Both full: no report from this address could pass, and its body isn't read.
    let (_, said) = upload_head(&service, 100, "203.0.113.9").await;
    assert!(said.starts_with("HTTP/1.1 429"), "{said}");
    assert!(said.contains("\"error\":\"rate_limited\""), "{said}");
}

#[tokio::test]
async fn reports_are_checked_and_rate_limited() {
    let service = start(false, false, true).await;
    let reports = format!("{}/api/v1/reports", service.url);

    let form = service
        .http
        .post(&reports)
        .header("content-type", "text/plain")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(form.status(), StatusCode::BAD_REQUEST);
    assert_eq!(form.json::<Value>().await.unwrap()["error"], "invalid");
    let garbage = service
        .http
        .post(&reports)
        .header("content-type", "application/json")
        .body("{\"kind\":")
        .send()
        .await
        .unwrap();
    assert_eq!(garbage.status(), StatusCode::BAD_REQUEST);
    let mut with_item = site_report("идея");
    with_item.item = Some(ReportItem {
        name: "x".to_owned(),
        text: "y".to_owned(),
    });
    assert_eq!(
        service.post(&with_item, "203.0.113.4").await.status(),
        StatusCode::BAD_REQUEST
    );

    // Declared too large: refused before a byte of the body is read.
    let address = service.url.trim_start_matches("http://");
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST /api/v1/reports HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY_BYTES + 1
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut answer = vec![0; 4096];
    let read = stream.read(&mut answer).await.unwrap();
    let answer = String::from_utf8_lossy(&answer[..read]);
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    assert!(answer.contains("\"error\":\"too_large\""), "{answer}");

    // Three from the site in ten minutes, dry run: taken with no issue number.
    for _ in 0..3 {
        let response = service.post(&site_report("идея"), "203.0.113.4").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.json::<Value>().await.unwrap(), json!({ "id": 0 }));
    }
    let limited = service.post(&site_report("идея"), "203.0.113.4").await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = limited.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=600).contains(&wait), "{wait}");
    assert_eq!(
        limited.json::<Value>().await.unwrap()["error"],
        "rate_limited"
    );
    assert_eq!(
        service
            .post(&site_report("идея"), "203.0.113.5")
            .await
            .status(),
        StatusCode::OK
    );
    // A dry run sends nothing anywhere.
    assert!(service.github.seen().is_empty() && service.telegram.seen().is_empty());
}

#[tokio::test]
async fn the_app_release_is_mapped_and_revalidated() {
    let service = start(false, false, false).await;
    let first = service.get("/api/v1/releases/latest", &[]).await;
    assert_eq!(first.status(), StatusCode::OK);
    let etag = first.headers()[header::ETAG].to_str().unwrap().to_owned();
    let release: Release = first.json().await.unwrap();
    // Not the newer draft, the prerelease or the data pack published after it.
    assert_eq!(release.tag_name, "v0.1.0");
    assert_eq!(release.html_url, "https://oracle.example/");
    assert_eq!(
        release
            .assets
            .iter()
            .map(|asset| (asset.browser_download_url.as_str(), asset.size))
            .collect::<Vec<_>>(),
        [
            (
                "https://oracle.example/download/v0.1.0/PoE2-Oracle-Setup-0.1.0.exe",
                INSTALLER.len() as u64
            ),
            (
                "https://oracle.example/download/v0.1.0/SHA256SUMS",
                SUMS.len() as u64
            ),
        ]
    );

    let again = service.get("/api/v1/releases/latest", &[]).await;
    assert_eq!(again.headers()[header::ETAG], etag.as_str());
    let unchanged = service
        .get("/api/v1/releases/latest", &[("if-none-match", &etag)])
        .await;
    assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);
    assert!(unchanged.bytes().await.unwrap().is_empty());
    let stale = service
        .get(
            "/api/v1/releases/latest",
            &[("if-none-match", "\"something else\"")],
        )
        .await;
    assert_eq!(stale.status(), StatusCode::OK);
    assert_eq!(
        service.github.requests_to(Method::GET, LISTING).len(),
        1,
        "listed once as the service started: the answers never ask GitHub"
    );
}

#[tokio::test]
async fn without_a_token_there_is_no_release() {
    let service = start(false, false, true).await;
    for path in [
        "/api/v1/releases/latest",
        "/api/v1/data/latest",
        "/download/latest",
        "/download/v0.1.0/SHA256SUMS",
    ] {
        assert_eq!(
            service.get(path, &[]).await.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "{path}"
        );
    }
    // The event stream says there's nothing to update to.
    let mut events = Events::of(service.events("203.0.113.20").await);
    assert_eq!(events.next().await.unwrap(), versions(true, None, None));
}

#[tokio::test]
async fn downloads_stream_the_release_files() {
    let service = start(false, false, false).await;
    let latest = service.get("/download/latest", &[]).await;
    assert_eq!(latest.status(), StatusCode::FOUND);
    let location = latest.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(location, "/download/v0.1.0/PoE2-Oracle-Setup-0.1.0.exe");

    for _ in 0..2 {
        let file = service
            .get(&location, &[("accept-encoding", "gzip, br")])
            .await;
        assert_eq!(file.status(), StatusCode::OK);
        let headers = file.headers().clone();
        assert_eq!(headers[header::CONTENT_TYPE], "application/octet-stream");
        assert_eq!(
            headers[header::CONTENT_LENGTH],
            INSTALLER.len().to_string().as_str()
        );
        assert_eq!(
            headers[header::CONTENT_DISPOSITION],
            "attachment; filename=\"PoE2-Oracle-Setup-0.1.0.exe\""
        );
        assert!(!headers.contains_key(header::CONTENT_ENCODING));
        assert_eq!(file.bytes().await.unwrap(), INSTALLER);
    }
    let fetched = service
        .github
        .requests_to(Method::GET, "/repos/mttzzz/poe2-oracle/releases/assets/1");
    assert_eq!(fetched.len(), 1, "kept in memory after the first download");

    let sums = service.get("/download/v0.1.0/SHA256SUMS", &[]).await;
    assert_eq!(sums.bytes().await.unwrap(), SUMS);
    let head = service
        .http
        .head(format!("{}/download/v0.1.0/SHA256SUMS", service.url))
        .send()
        .await
        .unwrap();
    assert_eq!(
        head.headers()[header::CONTENT_LENGTH],
        SUMS.len().to_string().as_str()
    );
    for missing in [
        "/download/v0.0.9/PoE2-Oracle-Setup-0.1.0.exe",
        "/download/v0.1.0/other.exe",
        // A draft's file: not published, not offered.
        "/download/v0.2.0/PoE2-Oracle-Setup-0.2.0.exe",
    ] {
        assert_eq!(
            service.get(missing, &[]).await.status(),
            StatusCode::NOT_FOUND,
            "{missing}"
        );
    }
}

#[tokio::test]
async fn the_download_button_hands_its_landing_tag_on_to_the_file() {
    let service = start(false, false, false).await;
    let file = "/download/v0.1.0/PoE2-Oracle-Setup-0.1.0.exe";
    for (query, location) in [
        ("", file.to_owned()),
        ("?from=reddit", format!("{file}?from=reddit")),
        ("?utm=x&from=evil&from=wiki", format!("{file}?from=wiki")),
        // A tag that is none of the published ones goes nowhere, whatever it holds.
        ("?from=evil", file.to_owned()),
        ("?from=reddit%0d%0aSet-Cookie:%20a=b", file.to_owned()),
    ] {
        let moved = service.get(&format!("/download/latest{query}"), &[]).await;
        assert_eq!(moved.status(), StatusCode::FOUND, "{query}");
        assert_eq!(
            moved.headers()[header::LOCATION],
            location.as_str(),
            "{query}"
        );
    }
    // The file is served the same with the tag on its address.
    let tagged = service
        .get(
            &format!("{file}?from=reddit"),
            &[("user-agent", "Mozilla/5.0")],
        )
        .await;
    assert_eq!(tagged.status(), StatusCode::OK);
    assert_eq!(tagged.bytes().await.unwrap(), INSTALLER);
}

#[tokio::test]
async fn the_data_pack_is_offered_and_served_like_a_release() {
    let service = start(false, false, false).await;
    let first = service.get("/api/v1/data/latest", &[]).await;
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()[header::CACHE_CONTROL], "no-cache");
    let etag = first.headers()[header::ETAG].to_str().unwrap().to_owned();
    let release: Release = first.json().await.unwrap();
    assert_eq!(release.tag_name, "data-2026092601");
    assert_eq!(release.html_url, "https://oracle.example/");
    assert_eq!(
        release
            .assets
            .iter()
            .map(|asset| (asset.browser_download_url.as_str(), asset.size))
            .collect::<Vec<_>>(),
        [
            (
                "https://oracle.example/download/data-2026092601/PoE2-Oracle-Data-2026092601.zip",
                DATA_PACK.len() as u64
            ),
            (
                "https://oracle.example/download/data-2026092601/SHA256SUMS",
                DATA_SUMS.len() as u64
            ),
        ]
    );
    let unchanged = service
        .get("/api/v1/data/latest", &[("if-none-match", &etag)])
        .await;
    assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);

    for _ in 0..2 {
        let pack = service
            .get(
                "/download/data-2026092601/PoE2-Oracle-Data-2026092601.zip",
                &[],
            )
            .await;
        assert_eq!(pack.status(), StatusCode::OK);
        assert_eq!(
            pack.headers()[header::CONTENT_DISPOSITION],
            "attachment; filename=\"PoE2-Oracle-Data-2026092601.zip\""
        );
        assert_eq!(pack.bytes().await.unwrap(), DATA_PACK);
    }
    let fetched = service
        .github
        .requests_to(Method::GET, "/repos/mttzzz/poe2-oracle/releases/assets/11");
    assert_eq!(fetched.len(), 1, "kept in memory after the first download");
    // Each release's own SHA256SUMS, by its tag.
    let sums = service
        .get("/download/data-2026092601/SHA256SUMS", &[])
        .await;
    assert_eq!(sums.bytes().await.unwrap(), DATA_SUMS);
    let sums = service.get("/download/v0.1.0/SHA256SUMS", &[]).await;
    assert_eq!(sums.bytes().await.unwrap(), SUMS);
    assert_eq!(
        service
            .get(
                "/download/data-2026092500/PoE2-Oracle-Data-2026092601.zip",
                &[]
            )
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn the_event_stream_tells_the_versions_and_each_new_release() {
    let service =
        start_tuned(|config| config.list_releases_every = Duration::from_millis(50)).await;
    let stream = service.events("203.0.113.30").await;
    assert_eq!(stream.headers()[header::CONTENT_TYPE], "text/event-stream");
    assert_eq!(stream.headers()[header::CACHE_CONTROL], "no-cache");
    assert!(
        !stream.headers().contains_key(header::CONTENT_ENCODING),
        "never compressed"
    );
    let mut events = Events::of(stream);
    assert_eq!(
        events.next().await.unwrap(),
        versions(true, Some("0.1.0"), Some(2026092601))
    );
    let app = service.get("/api/v1/releases/latest", &[]).await;
    let app_etag = app.headers()[header::ETAG].to_str().unwrap().to_owned();

    // A new data pack: announced, and the app's release stays as it was.
    service.releases.lock().insert(
        0,
        published(
            "data-2026092602",
            &[(13, "PoE2-Oracle-Data-2026092602.zip", DATA_PACK)],
        ),
    );
    assert_eq!(
        events.next().await.unwrap(),
        versions(false, Some("0.1.0"), Some(2026092602))
    );
    let unchanged = service
        .get("/api/v1/releases/latest", &[("if-none-match", &app_etag)])
        .await;
    assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        service.get("/download/latest", &[]).await.headers()[header::LOCATION],
        "/download/v0.1.0/PoE2-Oracle-Setup-0.1.0.exe"
    );

    // The next app release, first as a draft: the pack published meanwhile is told alone.
    let mut next = published("v0.1.1", &[(14, "PoE2-Oracle-Setup-0.1.1.exe", INSTALLER)]);
    next["draft"] = json!(true);
    service.releases.lock().insert(0, next);
    listed(
        &service.github,
        service.github.requests_to(Method::GET, LISTING).len() + 1,
    )
    .await;
    service.releases.lock().insert(
        0,
        published(
            "data-2026092603",
            &[(15, "PoE2-Oracle-Data-2026092603.zip", DATA_PACK)],
        ),
    );
    assert_eq!(
        events.next().await.unwrap(),
        versions(false, Some("0.1.0"), Some(2026092603))
    );
    service.releases.lock()[1]["draft"] = json!(false);
    assert_eq!(
        events.next().await.unwrap(),
        versions(false, Some("0.1.1"), Some(2026092603))
    );

    // Listed with the validator of the list the service holds: GitHub answers an unchanged list
    // with a bare 304.
    assert!(
        service
            .github
            .requests_to(Method::GET, LISTING)
            .iter()
            .skip(1)
            .all(|seen| seen.headers.contains_key(header::IF_NONE_MATCH))
    );
}

/// A stream from `client` that the service keeps, its first event read: the versions the service
/// starts with, and a `retry` of 15 s.
async fn kept(service: &Service, client: &str) -> Events {
    let mut events = Events::of(service.events(client).await);
    assert_eq!(
        events.next().await.unwrap(),
        versions(true, Some("0.1.0"), Some(2026092601))
    );
    events
}

/// A stream from `client` that the service has no place for: it tells the versions the service
/// starts with, with a `retry` of a minute, and ends.
async fn refused(service: &Service, client: &str) {
    let mut events = Events::of(service.events(client).await);
    assert_eq!(
        events.next().await.unwrap(),
        refusal(Some("0.1.0"), Some(2026092601))
    );
    assert_eq!(events.next().await, None, "a refused stream ends at once");
}

#[tokio::test]
async fn streams_past_the_caps_get_the_versions_and_end() {
    let service = start_tuned(|config| {
        config.event_streams = STREAMS_PER_CLIENT + 2;
    })
    .await;
    let mut open = Vec::new();
    for _ in 0..STREAMS_PER_CLIENT {
        open.push(kept(&service, "203.0.113.40").await);
    }
    // Past the address's cap. A refused stream gives no place back when it ends: the address is
    // still at its cap.
    refused(&service, "203.0.113.40").await;
    refused(&service, "203.0.113.40").await;
    // Nor does it take one: another address gets the service's last two.
    for _ in 0..2 {
        open.push(kept(&service, "203.0.113.41").await);
    }
    refused(&service, "203.0.113.42").await;

    // A stream whose app has gone gives its place back, to one stream.
    drop(open.remove(0));
    let started = Instant::now();
    loop {
        let mut events = Events::of(service.events("203.0.113.42").await);
        let first = events.next().await.unwrap();
        if first == versions(true, Some("0.1.0"), Some(2026092601)) {
            open.push(events);
            break;
        }
        assert_eq!(first, refusal(Some("0.1.0"), Some(2026092601)));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the closed stream's place is still taken"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    refused(&service, "203.0.113.43").await;
}

#[tokio::test]
async fn shutting_down_ends_the_streams_at_once() {
    let mut service = start(false, false, false).await;
    let mut events = Events::of(service.events("203.0.113.50").await);
    assert_eq!(
        events.next().await.unwrap(),
        versions(true, Some("0.1.0"), Some(2026092601))
    );
    let stopped = Instant::now();
    service.stop();
    assert_eq!(events.next().await, None, "the stream ends");
    // The requests in flight get 20 s to finish; an open stream doesn't hold the service that long.
    tokio::time::timeout(Duration::from_secs(5), &mut service.running)
        .await
        .expect("the service stops once the stream has ended")
        .unwrap();
    assert!(stopped.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn the_site_is_served_from_its_directories() {
    let service = start(false, false, true).await;
    let home = service.get("/", &[]).await;
    assert_eq!(home.status(), StatusCode::OK);
    let headers = home.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(
        headers[header::CONTENT_SECURITY_POLICY],
        "frame-ancestors 'none'"
    );
    assert_eq!(
        headers[header::REFERRER_POLICY],
        "strict-origin-when-cross-origin"
    );
    assert!(home.text().await.unwrap().contains("english"));
    let etag = headers[header::ETAG].to_str().unwrap();
    let unchanged = service.get("/", &[("if-none-match", etag)]).await;
    assert_eq!(unchanged.status(), StatusCode::NOT_MODIFIED);

    assert!(
        service
            .get("/ru/", &[])
            .await
            .text()
            .await
            .unwrap()
            .contains("русский")
    );
    for (book, text) in [("/guide/en/", "the guide"), ("/guide/ru/", "руководство")] {
        let page = service.get(book, &[]).await;
        assert_eq!(page.status(), StatusCode::OK, "{book}");
        assert!(page.text().await.unwrap().contains(text), "{book}");
    }
    for (path, target) in [
        ("/ru", "/ru/"),
        ("/guide/ru", "/guide/ru/"),
        ("/ru?lang=1", "/ru/?lang=1"),
    ] {
        let moved = service.get(path, &[]).await;
        assert_eq!(moved.status(), StatusCode::MOVED_PERMANENTLY, "{path}");
        assert_eq!(moved.headers()[header::LOCATION], target);
    }

    let picture = service.get("/images/panel.png", &[]).await;
    assert_eq!(
        picture.headers()[header::CACHE_CONTROL],
        "public, max-age=600"
    );
    assert_eq!(
        picture.bytes().await.unwrap().as_ref(),
        b"\x89PNG not really"
    );
    // The books link their pictures as `../images/`: the same files, the same way.
    let picture = service.get("/guide/images/panel.png", &[]).await;
    assert_eq!(picture.status(), StatusCode::OK);
    assert_eq!(
        picture.headers()[header::CACHE_CONTROL],
        "public, max-age=600"
    );
    assert_eq!(
        picture.bytes().await.unwrap().as_ref(),
        b"\x89PNG not really"
    );
    let license = service.get("/LICENSE-MIT.txt", &[]).await;
    assert_eq!(
        license.headers()[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );

    // Compressed for a browser that takes it, with a weak validator for the compressed body.
    let gzipped = service.get("/", &[("accept-encoding", "gzip")]).await;
    assert_eq!(gzipped.headers()[header::CONTENT_ENCODING], "gzip");
    assert!(
        gzipped.headers()[header::ETAG]
            .to_str()
            .unwrap()
            .starts_with("W/\"")
    );

    for missing in [
        "/ui/",
        "/ui",
        "/nothing.html",
        "/guide/..%2Findex.html",
        // The English book has no 404 page of its own here: the site's answers for it.
        "/guide/en/missing.html",
        "/images/",
        "/guide/images/",
    ] {
        let response = service.get(missing, &[]).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{missing}");
        assert!(
            response.text().await.unwrap().contains("not here"),
            "{missing}"
        );
    }
    // A book's missing page gets the book's own 404 page, in its language.
    let missing = service.get("/guide/ru/missing.html", &[]).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let headers = missing.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    assert!(!headers.contains_key(header::ETAG));
    assert!(!headers.contains_key(header::LAST_MODIFIED));
    assert!(missing.text().await.unwrap().contains("нет такой страницы"));
    assert_eq!(
        service.get("/healthz", &[]).await.text().await.unwrap(),
        "ok"
    );
}

/// Whether `response` says it depends on the reader's language: a cache keeps one per
/// Accept-Language and Cookie, and asks again before each use.
fn follows_the_language(response: &reqwest::Response) -> bool {
    let varies: Vec<String> = response
        .headers()
        .get_all(header::VARY)
        .iter()
        .flat_map(|value| value.to_str().unwrap().split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();
    ["accept-language", "cookie"]
        .iter()
        .all(|name| varies.iter().any(|varied| varied == name))
        && response
            .headers()
            .get(header::CACHE_CONTROL)
            .is_some_and(|value| value == "no-cache")
}

#[tokio::test]
async fn the_ways_in_lead_to_the_readers_language() {
    let service = start(false, false, true).await;
    let russian = ("accept-language", "ru-RU,ru;q=0.9,en;q=0.8");

    // A Russian browser goes on to the Russian landing page, with the query: the page it leads to
    // counts a tagged link's visit, and its script reads the tag to carry it to the download link.
    for (path, target) in [
        ("/", "/ru/"),
        ("/?from=reddit", "/ru/?from=reddit"),
        ("/?utm=x&from=forum", "/ru/?utm=x&from=forum"),
    ] {
        let moved = service.get(path, &[russian]).await;
        assert_eq!(moved.status(), StatusCode::FOUND, "{path}");
        assert_eq!(moved.headers()[header::LOCATION], target, "{path}");
        assert!(follows_the_language(&moved), "{path}");
    }
    let moved = service
        .http
        .head(format!("{}/", service.url))
        .header("cookie", "lang=ru")
        .send()
        .await
        .unwrap();
    assert_eq!(moved.status(), StatusCode::FOUND);
    assert_eq!(moved.headers()[header::LOCATION], "/ru/");
    // English picked on a switch, or neither language asked for: the English page itself.
    for headers in [&[russian, ("cookie", "lang=en")][..], &[][..]] {
        let home = service.get("/", headers).await;
        assert_eq!(home.status(), StatusCode::OK, "{headers:?}");
        assert!(follows_the_language(&home), "{headers:?}");
        assert!(
            home.text().await.unwrap().contains("english"),
            "{headers:?}"
        );
    }

    // The guide has no page of its own: each reader goes on to their book, with the query.
    for (path, headers, target) in [
        ("/guide/", &[][..], "/guide/en/"),
        ("/guide/", &[russian][..], "/guide/ru/"),
        (
            "/guide",
            &[("cookie", "theme=dark; lang=ru"), ("accept-language", "en")][..],
            "/guide/ru/",
        ),
        (
            "/guide/index.html?search=vendor",
            &[russian, ("cookie", "lang=en")][..],
            "/guide/en/?search=vendor",
        ),
    ] {
        let moved = service.get(path, headers).await;
        assert_eq!(moved.status(), StatusCode::FOUND, "{path} {headers:?}");
        assert_eq!(
            moved.headers()[header::LOCATION],
            target,
            "{path} {headers:?}"
        );
        assert!(follows_the_language(&moved), "{path} {headers:?}");
    }

    // A path that names its language is served as it is, whatever the reader's.
    for (path, headers, text) in [
        ("/ru/", &[("cookie", "lang=en")][..], "русский"),
        ("/index.html", &[russian][..], "english"),
        ("/guide/en/", &[("cookie", "lang=ru")][..], "the guide"),
        (
            "/guide/ru/",
            &[("accept-language", "en")][..],
            "руководство",
        ),
    ] {
        let page = service.get(path, headers).await;
        assert_eq!(page.status(), StatusCode::OK, "{path}");
        assert!(page.text().await.unwrap().contains(text), "{path}");
    }
}

/// The Moscow day it is, by the clock the service reads.
fn today() -> Day {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    Day::of(now as i64)
}

/// `report` with its `field` set to `value`.
fn with(mut report: Value, field: &str, value: Value) -> Value {
    report[field] = value;
    report
}

/// What the app tells of an install's `day`.
fn usage_of(day: Day) -> Value {
    json!({
        "install": "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f",
        "installed": day.minus(10).to_string(),
        "day": day.to_string(),
        "version": "0.2.8",
        "lang": "ru",
        "game_minutes": 95,
        "counts": {"price_check": 41, "start": 2},
    })
}

/// The uninstaller's word.
fn uninstall_of() -> Value {
    json!({
        "install": "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f",
        "installed": today().minus(40).to_string(),
        "version": "0.2.8",
    })
}

impl Service {
    /// `body` posted to `path` as the app does, from `client`.
    async fn tell(&self, path: &str, client: &str, body: &Value) -> reqwest::Response {
        self.http
            .post(format!("{}{path}", self.url))
            .header("x-forwarded-for", format!("10.9.9.9, {client}"))
            .json(body)
            .send()
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn usage_reports_are_taken_or_refused_with_the_status_the_protocol_names() {
    let service = start(false, false, true).await;
    let usage = "/api/v1/usage";
    // A day's numbers; the same ones again, which changes nothing; yesterday's, and tomorrow's.
    for day in [
        today(),
        today(),
        today().minus(1),
        today().minus(7),
        today().minus(-1),
    ] {
        let answer = service.tell(usage, "203.0.113.1", &usage_of(day)).await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT, "{day}");
        assert!(answer.bytes().await.unwrap().is_empty());
    }
    // A day gone, a day not yet begun, a rule broken, a body that is none.
    for (broken, what) in [
        (usage_of(today().minus(8)), "too late"),
        (usage_of(today().minus(-2)), "too early"),
        (with(usage_of(today()), "lang", json!("de")), "language"),
        (
            with(usage_of(today()), "install", json!("not-an-id")),
            "install",
        ),
        (
            with(usage_of(today()), "game_minutes", json!(1441)),
            "minutes",
        ),
        (json!([1, 2, 3]), "no report"),
    ] {
        let answer = service.tell(usage, "203.0.113.1", &broken).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{what}");
        assert!(!answer.text().await.unwrap().is_empty(), "{what}");
    }
    let not_json = service
        .http
        .post(format!("{}{usage}", service.url))
        .body("not json")
        .send()
        .await
        .unwrap();
    assert_eq!(not_json.status(), StatusCode::BAD_REQUEST);
    // Whatever Content-Type the sender says: the uninstaller isn't a browser.
    let plain = service
        .http
        .post(format!("{}{usage}", service.url))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(usage_of(today()).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(plain.status(), StatusCode::NO_CONTENT);
    // Only a POST.
    assert_eq!(
        service.get(usage, &[]).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn a_usage_body_over_the_limit_is_413_sized_or_streamed() {
    let service = start(false, false, true).await;
    let padded = format!("{}{}", usage_of(today()), " ".repeat(MAX_USAGE_BODY_BYTES));
    for path in ["/api/v1/usage", "/api/v1/uninstall"] {
        // With its length in the request: refused before the body is read.
        let sized = service
            .http
            .post(format!("{}{path}", service.url))
            .body(padded.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(sized.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
        // Without (chunked): refused when it crosses the limit.
        let chunks: Vec<Result<Vec<u8>, std::convert::Infallible>> = padded
            .as_bytes()
            .chunks(1500)
            .map(|chunk| Ok(chunk.to_vec()))
            .collect();
        let streamed = service
            .http
            .post(format!("{}{path}", service.url))
            .body(reqwest::Body::wrap_stream(futures_util::stream::iter(
                chunks,
            )))
            .send()
            .await
            .unwrap();
        assert_eq!(streamed.status(), StatusCode::PAYLOAD_TOO_LARGE, "{path}");
    }
}

#[tokio::test]
async fn an_address_that_sends_too_many_usage_reports_is_told_how_long_to_wait() {
    let service = start(false, false, true).await;
    let report = usage_of(today());
    for _ in 0..600 {
        let answer = service.tell("/api/v1/usage", "203.0.113.2", &report).await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    }
    let refused = service.tell("/api/v1/usage", "203.0.113.2", &report).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = refused.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=600).contains(&wait), "{wait} s");
    // Another address is not held up, and the uninstalls have counters of their own.
    let other = service.tell("/api/v1/usage", "203.0.113.3", &report).await;
    assert_eq!(other.status(), StatusCode::NO_CONTENT);
    let gone = service
        .tell("/api/v1/uninstall", "203.0.113.2", &uninstall_of())
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn an_uninstall_is_taken_or_refused_as_usage_is() {
    let service = start(false, false, true).await;
    let uninstall = "/api/v1/uninstall";
    for _ in 0..2 {
        let answer = service
            .tell(uninstall, "203.0.113.1", &uninstall_of())
            .await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    }
    let mut no_id = uninstall_of();
    no_id["install"] = json!("0F8C3A2E-6B1D-4C5E-9A7F-2D4B6E8C0A1F");
    let mut no_version = uninstall_of();
    no_version["version"] = json!("");
    for broken in [no_id, no_version, json!({}), json!("text")] {
        let answer = service.tell(uninstall, "203.0.113.1", &broken).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{broken}");
    }
    assert_eq!(
        service.get(uninstall, &[]).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn a_client_can_ask_which_address_the_service_sees() {
    let service = start(false, false, true).await;
    for (forwarded, key) in [
        ("10.9.9.9, 203.0.113.9", "203.0.113.9"),
        ("2001:db8:1:2:aaaa::1", "2001:db8:1:2::/64"),
    ] {
        let answer = service
            .get("/api/v1/ip", &[("x-forwarded-for", forwarded)])
            .await;
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(
            answer.headers()[header::CONTENT_TYPE],
            "text/plain; charset=utf-8"
        );
        assert_eq!(answer.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(answer.text().await.unwrap(), key);
    }
    // With no forwarding header it is the connection's own address.
    assert_eq!(
        service.get("/api/v1/ip", &[]).await.text().await.unwrap(),
        "127.0.0.1"
    );
}

#[tokio::test]
async fn a_page_gives_a_browser_the_visitor_cookie_once_and_a_bot_none() {
    let browser =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0";
    for (public_url, secure) in [
        ("https://oracle.example", true),
        ("http://poe2-oracle-main.lanes.internal", false),
    ] {
        let service = start_tuned(|config| config.public_url = public_url.to_owned()).await;
        let first = service.get("/", &[("user-agent", browser)]).await;
        assert_eq!(first.status(), StatusCode::OK);
        let cookie = first.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .to_owned();
        let (name_value, attributes) = cookie.split_once("; ").unwrap();
        let id = name_value.strip_prefix("oracle_visitor=").unwrap();
        assert_eq!(id.len(), 32, "{cookie}");
        assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()), "{cookie}");
        let expected = if secure {
            "Max-Age=34214400; Path=/; HttpOnly; SameSite=Lax; Secure"
        } else {
            "Max-Age=34214400; Path=/; HttpOnly; SameSite=Lax"
        };
        assert_eq!(attributes, expected, "{public_url}");
        // A browser that sends it back is given nothing; a guide page is a page too.
        for path in ["/", "/ru/", "/guide/en/"] {
            let again = service
                .get(path, &[("user-agent", browser), ("cookie", name_value)])
                .await;
            assert_eq!(again.status(), StatusCode::OK, "{path}");
            assert!(!again.headers().contains_key(header::SET_COOKIE), "{path}");
        }
        // A guide page given to a visitor who has none sets it there, as the landing page does.
        let guide = service.get("/guide/ru/", &[("user-agent", browser)]).await;
        assert!(guide.headers().contains_key(header::SET_COOKIE));
        // No cookie for a file, a missing page or a crawler, or a client that sends no User-Agent.
        for (path, agent) in [
            ("/ui/panel.js", Some(browser)),
            ("/nothing.html", Some(browser)),
            (
                "/",
                Some("Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)"),
            ),
            ("/", Some("curl/8.5.0")),
            ("/", None),
        ] {
            let headers: Vec<(&str, &str)> = agent
                .map(|agent| ("user-agent", agent))
                .into_iter()
                .collect();
            let answer = service.get(path, &headers).await;
            assert!(
                !answer.headers().contains_key(header::SET_COOKIE),
                "{path} {agent:?}"
            );
        }
    }
}
