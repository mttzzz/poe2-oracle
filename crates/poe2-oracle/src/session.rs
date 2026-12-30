//! The player's pathofexile.com web session -- the site's `POESESSID` cookie, taken from the
//! sign-in window (`crate::login`) -- and what carries it. Signed in, searches reach the player's
//! private leagues and the trade site's weighted sums (`stat_filters::Session`), and the site
//! takes twice as many of them.
//!
//! Signed out, the site gives the app a `POESESSID` of its own with the first search's answer, as
//! it does any visitor, and the app sends that one back, as any browser does
//! ([`TradeSession::keep_given`]). Without it every request was a new visitor to the site, which
//! takes only some two dozen new ones at once from an address, then two a minute, and refuses the
//! next for ten minutes: `429` with `Retry-After: 600` and none of the limits it publishes. On
//! 2026-12-30, from one address and at one pace, it refused the 30th request without the cookie,
//! and took all 46 with it.
//!
//! The session is a key to the player's web account, so it goes nowhere it isn't needed:
//! - it is kept in the Windows Credential Manager (`platform::credentials`), never in the settings
//!   file, the log or the diagnostics report, and a `Debug` print of anything holding it masks it;
//!   the sign-in window's browser keeps no copy (`platform::login_window`);
//! - it is sent only as `Cookie: POESESSID=<value>`, and only to `https://www.pathofexile.com` and
//!   `https://ru.pathofexile.com` -- by [`SessionHttpClient`] for the app's HTTP requests; never to
//!   poe2scout, GGG's CDN (item images, exchange prices) or GitHub.
//!   A redirect to another host drops it (reqwest strips `Cookie` on a cross-host redirect), and
//!   the session check follows no redirect at all.
//!
//! The visitor's cookie goes to the same hosts only and is kept in memory alone, for the run.
//!
//! [`TradeSession`] holds both, which the HTTP client shares;
//! [`SessionStatus`] is what the app knows of it -- checked against the account page at startup,
//! and before a sign-in keeps it ([`check_candidate`]) -- for the settings window and the panel.
//! Both are GPUI globals.

use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};

use gpui::{App, Global};
use http_client::http::header::{COOKIE, SET_COOKIE};
use http_client::http::{HeaderMap, HeaderValue};
use http_client::{AsyncBody, HttpClient, Request, Response, Uri, Url};
use parking_lot::RwLock;
use trade_client::account::{self, AccountCheck};

/// The Credential Manager entry the session is saved under. `packaging/installer.nsi` deletes it
/// by this same name on uninstall: a rename changes both.
pub const CREDENTIAL_TARGET: &str = "PoE2 Oracle/pathofexile.com";
/// The entry's user name: what the secret is.
#[cfg(target_os = "windows")]
const CREDENTIAL_USER: &str = "POESESSID";

/// The hosts the session belongs to: the trade sites, the only ones it is sent to.
const SESSION_HOSTS: [&str; 2] = ["www.pathofexile.com", "ru.pathofexile.com"];

/// The session itself, or none, and the cookie the site gave the app as a visitor. Cheap to clone:
/// every clone shares them, so the HTTP client sees a sign-in or sign-out at once.
#[derive(Clone, Default)]
pub struct TradeSession(Arc<RwLock<Cookies>>);

#[derive(Default)]
struct Cookies {
    /// The player's session, from the sign-in window.
    session: Option<String>,
    /// What the site gave whoever came without a cookie, or with one it doesn't know.
    visitor: Option<String>,
    /// The site gave `visitor` in place of `session`: it doesn't know that one any more.
    dropped: bool,
}

impl Global for TradeSession {}

impl TradeSession {
    pub fn new(session: Option<String>) -> TradeSession {
        TradeSession(Arc::new(RwLock::new(Cookies {
            session,
            ..Cookies::default()
        })))
    }

    pub fn set(&self, session: String) {
        let mut cookies = self.0.write();
        cookies.session = Some(session);
        cookies.dropped = false;
    }

    pub fn clear(&self) {
        *self.0.write() = Cookies::default();
    }

    pub fn is_signed_in(&self) -> bool {
        self.0.read().session.is_some()
    }

    /// The `Cookie` header of a request to the trade site: the player's session, or -- signed out,
    /// or once the site doesn't know that one -- the visitor's.
    pub fn cookie(&self) -> Option<HeaderValue> {
        let cookies = self.0.read();
        let session = cookies.session.as_deref().filter(|_| !cookies.dropped);
        cookie_header(session.or(cookies.visitor.as_deref())?)
    }

    /// Keeps the cookie the trade site's `answer` sets, if it sets one, for the next requests, as
    /// a browser does; `sent` is the `Cookie` its request carried. The site sets one for whoever
    /// comes without any or with one it doesn't know (checked 2026-12-30), so in answer to the
    /// player's session it means that this one is gone: the requests go on as a visitor's. The
    /// session stays saved, and the settings say that it isn't accepted once the account page is
    /// asked ([`check`]).
    fn keep_given(&self, sent: Option<&HeaderValue>, answer: &HeaderMap) {
        let Some(given) = given_session(answer) else {
            return;
        };
        let mut cookies = self.0.write();
        let session = cookies.session.as_deref();
        if session == Some(given.as_str()) {
            return;
        }
        let of_session = sent.is_some() && sent == session.and_then(cookie_header).as_ref();
        if of_session && !cookies.dropped {
            log::warn!("the trade site doesn't know the pathofexile.com session any more");
        } else {
            log::info!("the trade site gave the app a visitor's cookie");
        }
        cookies.dropped |= of_session;
        cookies.visitor = Some(given);
    }
}

/// `POESESSID=<session>` for a `Cookie` header, marked sensitive so that no `Debug` print of a
/// request shows it.
fn cookie_header(session: &str) -> Option<HeaderValue> {
    let mut cookie = HeaderValue::from_str(&format!("POESESSID={session}")).ok()?;
    cookie.set_sensitive(true);
    Some(cookie)
}

/// The session an answer's headers set: `Set-Cookie: POESESSID=<session>; path=/; ...`.
fn given_session(answer: &HeaderMap) -> Option<String> {
    answer
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|cookie| cookie.to_str().ok()?.strip_prefix("POESESSID="))
        .find_map(|cookie| parse(cookie.split(';').next()?))
}

impl fmt::Debug for TradeSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shown = if self.is_signed_in() {
            "<hidden>"
        } else {
            "<none>"
        };
        f.debug_tuple("TradeSession").field(&shown).finish()
    }
}

/// Whether a request to `uri` may carry the session: https to one of the trade sites' hosts, on
/// the default port.
fn is_session_host(uri: &Uri) -> bool {
    uri.scheme_str() == Some("https")
        && uri.port_u16().is_none_or(|port| port == 443)
        && uri.host().is_some_and(|host| {
            SESSION_HOSTS
                .iter()
                .any(|session_host| host.eq_ignore_ascii_case(session_host))
        })
}

/// The app's HTTP client: its own (`http_clients::Clients::app`), plus the cookie on every request
/// to a trade site host (`is_session_host`) -- the player's session or the visitor's -- and what
/// those hosts' answers say of it ([`TradeSession::keep_given`]). Everything else passes through
/// untouched. The app's own requests carry no other cookie, so the header is set, not merged.
///
/// Every answer's body is read inside reqwest's tokio runtime ([`InRuntime`]): the app's own client
/// has a read timeout, and reqwest starts its timer on a body's first read -- a tokio timer,
/// which panics when started outside a tokio runtime. GPUI's executors, where the app reads
/// bodies, aren't tokio's.
pub struct SessionHttpClient {
    inner: Arc<dyn HttpClient>,
    session: TradeSession,
}

impl SessionHttpClient {
    pub fn new(inner: Arc<dyn HttpClient>, session: TradeSession) -> SessionHttpClient {
        SessionHttpClient { inner, session }
    }
}

impl HttpClient for SessionHttpClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        self.inner.user_agent()
    }

    fn proxy(&self) -> Option<&Url> {
        self.inner.proxy()
    }

    fn send(
        &self,
        mut request: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Response<AsyncBody>>> + Send + 'static>> {
        let session = is_session_host(request.uri()).then(|| self.session.clone());
        let sent = session.as_ref().and_then(TradeSession::cookie);
        if let Some(cookie) = &sent {
            request.headers_mut().insert(COOKIE, cookie.clone());
        }
        let response = self.inner.send(request);
        Box::pin(async move {
            let response = response.await?;
            if let Some(session) = session {
                session.keep_given(sent.as_ref(), response.headers());
            }
            Ok(response.map(|body| AsyncBody::from_reader(InRuntime(body))))
        })
    }
}

/// An answer's body, each read of it made inside reqwest's tokio runtime (see
/// [`SessionHttpClient`]).
struct InRuntime(AsyncBody);

impl futures::AsyncRead for InRuntime {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let _runtime = reqwest_client::runtime().enter();
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

/// `value` if it can be the session id, `None` if not: a POESESSID is 32 hex digits, and letting
/// through only ASCII letters and digits means nothing in it can change what the `Cookie` header
/// says.
pub fn parse(value: &str) -> Option<String> {
    ((16..=128).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .then(|| value.to_owned())
}

/// What the app knows about the session, as the settings window shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SessionStatus {
    #[default]
    SignedOut,
    /// The account page is being asked.
    Checking,
    /// The site accepts the session -- for this account, when its page names it.
    SignedIn { account: Option<String> },
    /// The site doesn't accept the session (any more): it expired, or the player signed out on
    /// the site.
    Invalid,
    /// The check got no answer (no network, an outage); the session is used as it is.
    Unchecked(String),
}

impl Global for SessionStatus {}

impl SessionStatus {
    /// Whether what a session enables is offered: one is stored, and the site hasn't refused it.
    pub fn signed_in(&self) -> bool {
        matches!(
            self,
            SessionStatus::Checking | SessionStatus::SignedIn { .. } | SessionStatus::Unchecked(_)
        )
    }
}

/// Whether the app holds a session the site hasn't refused ([`SessionStatus::signed_in`]).
pub fn held(cx: &App) -> bool {
    cx.try_global::<SessionStatus>()
        .is_some_and(SessionStatus::signed_in)
}

/// Bumped by every sign-in, sign-out and check: a check's answer is taken only while it still
/// speaks for the stored session.
static CHECKS: AtomicU64 = AtomicU64::new(0);

/// The trade site refused a weighted sum since the account page last accepted the session
/// ([`sum_refused`]).
static SUMS_REFUSED: AtomicBool = AtomicBool::new(false);

/// The session saved by the last sign-in, if any; one that can't be read counts as signed out.
#[cfg(target_os = "windows")]
pub fn load() -> TradeSession {
    match crate::platform::credentials::read(CREDENTIAL_TARGET) {
        Ok(saved) => TradeSession::new(saved.as_deref().and_then(parse)),
        Err(err) => {
            log::warn!("reading the saved pathofexile.com session failed: {err:#}");
            TradeSession::default()
        }
    }
}

/// The HTTP client [`SessionHttpClient`] wraps, without the stored session: a session the sign-in
/// window found is checked through it, carrying that one instead ([`check_candidate`]).
struct InnerClient(Arc<dyn HttpClient>);

impl Global for InnerClient {}

/// Makes `session` -- the one the app's HTTP client was built with, around `inner` -- the app's,
/// and checks it if there is one. A sign-in the app didn't live to finish may have left its
/// browser's profile behind: that goes first.
pub fn init(session: TradeSession, inner: Arc<dyn HttpClient>, cx: &mut App) {
    #[cfg(target_os = "windows")]
    crate::platform::login_window::wipe_profiles();
    cx.set_global(session);
    cx.set_global(InnerClient(inner));
    cx.set_global(SessionStatus::SignedOut);
    check(cx);
}

/// Asks the account page about `session` -- one the sign-in window found, not the app's -- through
/// a client that carries it instead of the stored one, to the same hosts only.
pub fn check_candidate(
    session: String,
    cx: &App,
) -> impl Future<Output = anyhow::Result<AccountCheck>> + use<> {
    let client: Arc<dyn HttpClient> = Arc::new(SessionHttpClient::new(
        cx.global::<InnerClient>().0.clone(),
        TradeSession::new(Some(session)),
    ));
    async move { account::check_session(&client).await }
}

/// Signs in with `session`, which the account page just accepted (for `account`, when the page
/// names it): saved in the Credential Manager, and used from the next request on.
#[cfg(target_os = "windows")]
pub fn sign_in(session: String, account: Option<String>, cx: &mut App) -> anyhow::Result<()> {
    crate::platform::credentials::write(CREDENTIAL_TARGET, CREDENTIAL_USER, &session)?;
    cx.global::<TradeSession>().set(session);
    CHECKS.fetch_add(1, Ordering::Relaxed);
    SUMS_REFUSED.store(false, Ordering::Relaxed);
    cx.set_global(SessionStatus::SignedIn { account });
    log::info!("pathofexile.com session saved");
    Ok(())
}

/// Forgets the session: deleted from the Credential Manager, and no longer sent.
#[cfg(target_os = "windows")]
pub fn sign_out(cx: &mut App) {
    if let Err(err) = crate::platform::credentials::delete(CREDENTIAL_TARGET) {
        log::warn!("deleting the saved pathofexile.com session failed: {err:#}");
    }
    cx.global::<TradeSession>().clear();
    CHECKS.fetch_add(1, Ordering::Relaxed);
    cx.set_global(SessionStatus::SignedOut);
    log::info!("pathofexile.com session forgotten");
}

/// Asks the account page about the stored session and shows the answer: at start, and whenever
/// the trade site refuses what only a signed-in account may search (a weighted sum). One at a
/// time: while a check is under way, its answer is the one coming.
pub fn check(cx: &mut App) {
    if matches!(
        cx.try_global::<SessionStatus>(),
        Some(SessionStatus::Checking)
    ) {
        return;
    }
    let check = CHECKS.fetch_add(1, Ordering::Relaxed) + 1;
    if !cx.global::<TradeSession>().is_signed_in() {
        cx.set_global(SessionStatus::SignedOut);
        return;
    }
    cx.set_global(SessionStatus::Checking);
    let client = cx.http_client();
    cx.spawn(async move |cx| {
        let status = match account::check_session(&client).await {
            Ok(AccountCheck::SignedIn { account }) => SessionStatus::SignedIn { account },
            Ok(AccountCheck::SignedOut) => SessionStatus::Invalid,
            Err(err) => SessionStatus::Unchecked(format!("{err:#}")),
        };
        // No account name in the log: the diagnostics report sends the log along.
        match &status {
            SessionStatus::SignedIn { .. } => log::info!("pathofexile.com session accepted"),
            SessionStatus::Invalid => log::warn!("pathofexile.com session refused"),
            SessionStatus::Unchecked(err) => {
                log::warn!("checking the pathofexile.com session failed: {err}")
            }
            _ => {}
        }
        cx.update(|cx| {
            if CHECKS.load(Ordering::Relaxed) == check {
                if matches!(status, SessionStatus::SignedIn { .. }) {
                    SUMS_REFUSED.store(false, Ordering::Relaxed);
                }
                cx.set_global(status);
            }
        });
    })
    .detach();
}

/// Whether a search may ask the trade site to add stats up -- a weighted sum, which it takes only
/// from a signed-in account (`stat_filters::Session`). A session the account page accepted may,
/// and so may one the check couldn't reach the site about, sent as it is -- until the trade site
/// refuses a sum ([`sum_refused`]); then only once the account page accepts the session again.
/// One being checked, refused or missing may not.
pub fn sums_allowed(cx: &App) -> bool {
    match cx.try_global::<SessionStatus>() {
        Some(SessionStatus::SignedIn { .. }) => true,
        Some(SessionStatus::Unchecked(_)) => !SUMS_REFUSED.load(Ordering::Relaxed),
        _ => false,
    }
}

/// The trade site refused a weighted sum: it doesn't take the session for a signed-in one. The
/// account page is asked again, and no search sends a sum until it accepts the session.
pub fn sum_refused(cx: &mut App) {
    SUMS_REFUSED.store(true, Ordering::Relaxed);
    check(cx);
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    use futures::AsyncReadExt as _;
    use futures::executor::block_on;
    use parking_lot::Mutex;
    use reqwest_client::ReqwestClient;

    use super::*;

    const SESSION: &str = "0123456789abcdef0123456789abcdef";
    /// Two visitors' cookies, as the site gives them.
    const VISITOR: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const NEXT_VISITOR: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const SEARCH: &str = "https://www.pathofexile.com/api/trade2/search/Standard";

    /// The app's real client stand-in: records each request's URL and `Cookie` header, and answers
    /// with the cookies in `gives`, one each time while there are any.
    #[derive(Default)]
    struct Recorder {
        requests: Mutex<Vec<(String, Option<String>)>>,
        gives: Mutex<Vec<&'static str>>,
    }

    impl HttpClient for Recorder {
        fn user_agent(&self) -> Option<&HeaderValue> {
            None
        }

        fn proxy(&self) -> Option<&Url> {
            None
        }

        fn send(
            &self,
            request: Request<AsyncBody>,
        ) -> Pin<Box<dyn Future<Output = anyhow::Result<Response<AsyncBody>>> + Send + 'static>>
        {
            let cookie = request
                .headers()
                .get(COOKIE)
                .map(|cookie| cookie.to_str().unwrap().to_owned());
            self.requests
                .lock()
                .push((request.uri().to_string(), cookie));
            let given = self.gives.lock().pop();
            Box::pin(async move {
                let mut answer = Response::new(AsyncBody::default());
                if let Some(given) = given {
                    // As the site sets it (2026-12-30).
                    let cookie = format!(
                        "POESESSID={given}; path=/; domain=.pathofexile.com; secure; HttpOnly; \
                         SameSite=Lax"
                    );
                    let cookie = HeaderValue::from_str(&cookie).unwrap();
                    answer.headers_mut().insert(SET_COOKIE, cookie);
                }
                Ok(answer)
            })
        }
    }

    /// The `POESESSID` a request to `url` carries, its answer setting `gives`.
    fn asks(session: &TradeSession, url: &str, gives: Option<&'static str>) -> Option<String> {
        let recorder = Arc::new(Recorder::default());
        recorder.gives.lock().extend(gives);
        let client = SessionHttpClient::new(recorder.clone(), session.clone());
        block_on(client.get(url, AsyncBody::default(), true)).unwrap();
        let cookie = recorder.requests.lock()[0].1.clone()?;
        Some(cookie.strip_prefix("POESESSID=").unwrap().to_owned())
    }

    /// Each URL's `Cookie` header as `SessionHttpClient` sends it with `session`.
    fn cookies_sent(session: &TradeSession, urls: &[&str]) -> Vec<Option<String>> {
        let recorder = Arc::new(Recorder::default());
        let client = SessionHttpClient::new(recorder.clone(), session.clone());
        for url in urls {
            // The request is handed on synchronously; the response isn't needed.
            drop(client.get(url, AsyncBody::default(), true));
        }
        let requests = recorder.requests.lock();
        assert_eq!(requests.len(), urls.len());
        requests.iter().map(|(_, cookie)| cookie.clone()).collect()
    }

    #[test]
    fn the_cookie_goes_to_both_trade_sites_only() {
        let session = TradeSession::new(Some(SESSION.to_owned()));
        let cookie = Some(format!("POESESSID={SESSION}"));
        assert_eq!(
            cookies_sent(
                &session,
                &[
                    "https://www.pathofexile.com/api/trade2/search/Standard",
                    "https://ru.pathofexile.com/api/trade2/fetch/a1?query=Q",
                    "https://www.pathofexile.com:443/my-account",
                ],
            ),
            [cookie.clone(), cookie.clone(), cookie]
        );
        assert_eq!(
            cookies_sent(
                &session,
                &[
                    "http://www.pathofexile.com/api/trade2/data/leagues",
                    "https://www.pathofexile.com:8443/api/trade2/data/leagues",
                    "https://pathofexile.com/my-account",
                    "https://www.pathofexile.com.example.org/my-account",
                    "https://web.poecdn.com/image/Art/2DItems/Currency/CurrencyRerollRare.png",
                    "https://web.poecdn.com/api/currency-exchange/poe2/1790157600",
                    "https://api.poe2scout.com/poe2/Leagues/Standard/Items",
                    "https://api.github.com/repos/mttzzz/poe2-oracle/releases/latest",
                ],
            ),
            [None, None, None, None, None, None, None, None]
        );
    }

    #[test]
    fn nothing_is_sent_while_signed_out() {
        let session = TradeSession::new(Some(SESSION.to_owned()));
        session.clear();
        assert_eq!(
            cookies_sent(
                &session,
                &[
                    "https://www.pathofexile.com/my-account",
                    "https://ru.pathofexile.com/api/trade2/fetch/a1?query=Q",
                ],
            ),
            [None, None]
        );
        // A sign-in reaches the client built before it: the clones share the value.
        let client_side = session.clone();
        session.set(SESSION.to_owned());
        assert_eq!(
            cookies_sent(&client_side, &["https://www.pathofexile.com/my-account"]),
            [Some(format!("POESESSID={SESSION}"))]
        );
    }

    #[test]
    fn a_visitor_sends_back_the_cookie_the_site_gave() {
        let session = TradeSession::default();
        // Another host's cookie is none of the trade site's.
        let elsewhere = "https://web.poecdn.com/api/currency-exchange/poe2/1790157600";
        assert_eq!(asks(&session, elsewhere, Some(NEXT_VISITOR)), None);
        assert_eq!(asks(&session, SEARCH, Some(VISITOR)), None);
        assert_eq!(asks(&session, SEARCH, None).as_deref(), Some(VISITOR));
        let russian = "https://ru.pathofexile.com/api/trade2/fetch/a1?query=Q";
        assert_eq!(asks(&session, russian, None).as_deref(), Some(VISITOR));
        assert_eq!(asks(&session, elsewhere, None), None);
        // One the site has forgotten: it gives another.
        assert_eq!(
            asks(&session, SEARCH, Some(NEXT_VISITOR)).as_deref(),
            Some(VISITOR)
        );
        assert_eq!(asks(&session, SEARCH, None).as_deref(), Some(NEXT_VISITOR));
        // Not a session: a cookie taken back.
        assert_eq!(
            asks(&session, SEARCH, Some("deleted")).as_deref(),
            Some(NEXT_VISITOR)
        );
        assert_eq!(asks(&session, SEARCH, None).as_deref(), Some(NEXT_VISITOR));
        assert!(!session.is_signed_in());
    }

    #[test]
    fn the_players_session_goes_until_the_site_forgets_it() {
        let session = TradeSession::default();
        asks(&session, SEARCH, Some(VISITOR));
        session.set(SESSION.to_owned());
        assert_eq!(asks(&session, SEARCH, None).as_deref(), Some(SESSION));
        assert_eq!(
            asks(&session, SEARCH, Some(SESSION)).as_deref(),
            Some(SESSION)
        );
        assert_eq!(
            asks(&session, SEARCH, Some(NEXT_VISITOR)).as_deref(),
            Some(SESSION)
        );
        // Expired: every request with it would be a new visitor's again.
        assert_eq!(asks(&session, SEARCH, None).as_deref(), Some(NEXT_VISITOR));
        assert!(session.is_signed_in(), "still saved, for the account page");
        let signed_in_anew = "cccccccccccccccccccccccccccccccc";
        session.set(signed_in_anew.to_owned());
        assert_eq!(
            asks(&session, SEARCH, None).as_deref(),
            Some(signed_in_anew)
        );
        session.clear();
        assert_eq!(asks(&session, SEARCH, None), None);
    }

    #[test]
    fn an_answer_to_a_visitor_doesnt_undo_a_sign_in() {
        let session = TradeSession::default();
        let recorder = Arc::new(Recorder::default());
        recorder.gives.lock().push(VISITOR);
        let client = SessionHttpClient::new(recorder, session.clone());
        let on_its_way = client.get(SEARCH, AsyncBody::default(), true);
        session.set(SESSION.to_owned());
        block_on(on_its_way).unwrap();
        assert_eq!(asks(&session, SEARCH, None).as_deref(), Some(SESSION));
    }

    #[test]
    fn debug_prints_never_show_the_session() {
        let session = TradeSession::new(Some(SESSION.to_owned()));
        assert!(!format!("{session:?}").contains(SESSION));
        assert!(!format!("{:?}", session.cookie().unwrap()).contains(SESSION));
    }

    #[test]
    fn only_a_bare_session_id_is_taken() {
        assert_eq!(parse(SESSION), Some(SESSION.to_owned()));
        // Nothing that could say more than one cookie, or isn't a session at all.
        assert_eq!(parse(&format!("{SESSION}; other=1")), None);
        assert_eq!(parse(&format!("{SESSION}\r\nX-Other: 1")), None);
        assert_eq!(parse(&format!("POESESSID={SESSION}")), None);
        assert_eq!(parse(&format!(" {SESSION}")), None);
        assert_eq!(parse("короткий"), None);
        assert_eq!(parse("abc"), None);
        assert_eq!(parse(""), None);
    }

    /// A server on this machine that reads one request, sends `answer` and then keeps the
    /// connection open without a word for `quiet`.
    fn quiet_server(answer: &'static [u8], quiet: Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(answer);
            std::thread::sleep(quiet);
        });
        url
    }

    #[test]
    fn a_server_gone_quiet_fails_the_read_instead_of_holding_it() {
        let reqwest = ReqwestClient::proxy_user_agent_and_read_timeout(
            None,
            "test",
            Some(Duration::from_secs(1)),
        )
        .unwrap();
        let client = SessionHttpClient::new(Arc::new(reqwest), TradeSession::default());
        // Off tokio, as on GPUI's executors.
        let read = |url: String| {
            let started = Instant::now();
            let body = block_on(async {
                let mut response = client.get(&url, AsyncBody::default(), false).await?;
                let mut body = String::new();
                response.body_mut().read_to_string(&mut body).await?;
                anyhow::Ok(body)
            });
            (body.ok(), started.elapsed())
        };

        let (whole, _) = read(quiet_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
            Duration::ZERO,
        ));
        assert_eq!(whole.as_deref(), Some("ok"));
        // Two of the ten bytes promised, then silence: the read gives up long before the server
        // would hang up.
        let (cut, waited) = read(quiet_server(
            b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nok",
            Duration::from_secs(10),
        ));
        assert_eq!(cut, None);
        assert!(waited < Duration::from_secs(5), "waited {waited:?}");
    }
}
