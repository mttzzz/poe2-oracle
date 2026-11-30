//! `POST /api/v1/usage` and `POST /api/v1/uninstall`: what the app says of an install -- its day of
//! use, and its end -- while the player leaves «Отправлять анонимную статистику» on
//! ([`oracle_protocol::UsageReport`], [`oracle_protocol::UninstallReport`]).
//!
//! A usage report is one install's day as running totals: the app sends a day as often as it
//! likes, and the service keeps, of each number, the largest it was told, in the row of the
//! install and the day ([`crate::rows::InstallDay`]). An uninstall is one row of the day the
//! uninstaller said it ([`crate::rows::Uninstalled`]). Both are kept in Redis for 120 days after
//! their day, for the hive's archive to take out.
//!
//! The answer is 204 when the service took the numbers -- or, for the owner's address, when it
//! dropped them, which the sender can't tell; 400 when the body is no report, breaks a rule the
//! app runs too ([`oracle_protocol::UsageReport::check`]) or is of a day the service no longer
//! takes (more than [`USAGE_LATE_DAYS`] before today, or after tomorrow); 413 when the body is over
//! [`MAX_USAGE_BODY_BYTES`]; 408 when it comes too slowly; 429 with `Retry-After` when one
//! address sends too many ([`crate::limits::Telemetry`]); 503 with `Retry-After` when Redis can't
//! keep the numbers, so that the app sends them again. A body is read as JSON whatever its
//! `Content-Type` says: the uninstaller is not a browser, and what it posts with is its own.
//!
//! Nothing here is logged with an install's id or an address.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use oracle_protocol::{
    Day, MAX_USAGE_BODY_BYTES, USAGE_LATE_DAYS, UninstallReport, UsageProblem, UsageReport,
};
use serde::de::DeserializeOwned;
use tracing::warn;

use crate::agent::Version;
use crate::distinct::Who;
use crate::limits::{self, Telemetry};
use crate::reports::{Unread, bounded, read};
use crate::rows::{self, InstallDay, Kind, Uninstalled};
use crate::store::{Put, Slot};
use crate::{App, moscow};

/// The longest a body may take to arrive: it is at most [`MAX_USAGE_BODY_BYTES`].
const BODY_TIMEOUT: Duration = Duration::from_secs(10);
/// The most of a parse error the sender is told: it may quote whatever the body holds.
const ERROR_CHARS: usize = 200;
/// The wait a sender is told while Redis can't keep what it sent, in seconds.
const UNAVAILABLE_RETRY_AFTER: u64 = 60;

/// `POST /api/v1/usage`.
pub async fn usage(State(app): State<Arc<App>>, request: Request) -> Response {
    take_usage(&app, request, moscow::now()).await
}

/// `POST /api/v1/uninstall`.
pub async fn uninstall(State(app): State<Arc<App>>, request: Request) -> Response {
    take_uninstall(&app, request, moscow::now()).await
}

async fn take_usage(app: &App, request: Request, now: i64) -> Response {
    let (report, who) = match read_report::<UsageReport>(request).await {
        Ok(read) => read,
        Err(answer) => return *answer,
    };
    if let Err(problem) = report.check() {
        return refused(explain(problem));
    }
    // The app's day is its own clock's: a PC offline for a week still tells what it did, and a
    // clock a little ahead is no reason to lose a day.
    let today = Day::of(now);
    if report.day < today.minus(USAGE_LATE_DAYS) {
        return refused("that day is no longer taken");
    }
    if report.day > today.minus(-1) {
        return refused("that day hasn't begun");
    }
    if app.owner_request(&who, now).await {
        return no_content();
    }
    let counters = limits::telemetry(Telemetry::Usage, who.client(), now);
    if let Err(wait) = app.store.admit(&counters, now).await {
        return rate_limited(wait);
    }
    let known = app.releases.known_versions().await;
    let row = InstallDay::of(&report, Version::bound(Some(&report.version), &known));
    let key = Kind::Usage.key(report.day);
    let slot = Slot {
        key: &key,
        field: &report.install,
        expires_at: rows::expires_at(report.day),
        max_rows: rows::MAX_ROWS,
    };
    kept(app.store.merge_usage(&slot, &row, now).await, now)
}

async fn take_uninstall(app: &App, request: Request, now: i64) -> Response {
    let (report, who) = match read_report::<UninstallReport>(request).await {
        Ok(read) => read,
        Err(answer) => return *answer,
    };
    if let Err(problem) = report.check() {
        return refused(explain(problem));
    }
    if app.owner_request(&who, now).await {
        return no_content();
    }
    let counters = limits::telemetry(Telemetry::Uninstall, who.client(), now);
    if let Err(wait) = app.store.admit(&counters, now).await {
        return rate_limited(wait);
    }
    let known = app.releases.known_versions().await;
    let row = Uninstalled {
        installed: report.installed,
        version: Version::bound(Some(&report.version), &known).to_string(),
    };
    // The report has no day of its own: it is kept under the day it was told.
    let day = Day::of(now);
    let key = Kind::Uninstall.key(day);
    let slot = Slot {
        key: &key,
        field: &report.install,
        expires_at: rows::expires_at(day),
        max_rows: rows::MAX_ROWS,
    };
    kept(app.store.put_uninstall(&slot, &row, now).await, now)
}

/// The body of `request` read as a `T`, and who sent it; or the answer to give instead.
async fn read_report<T: DeserializeOwned>(request: Request) -> Result<(T, Who), Box<Response>> {
    let who = Who::of(&request);
    let (parts, body) = request.into_parts();
    let declared = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse::<u64>().ok());
    if declared.is_some_and(|length| length > MAX_USAGE_BODY_BYTES as u64) {
        return Err(Box::new(too_large()));
    }
    let read = read(body, declared, MAX_USAGE_BODY_BYTES);
    let bytes = match tokio::time::timeout(BODY_TIMEOUT, read).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(Unread::TooLarge)) => return Err(Box::new(too_large())),
        Ok(Err(Unread::Broken(error))) => {
            return Err(Box::new(refused(&format!("unreadable body: {error}"))));
        }
        Err(_) => {
            let message = format!("the body didn't arrive in {} s", BODY_TIMEOUT.as_secs());
            return Err(Box::new(
                (StatusCode::REQUEST_TIMEOUT, message).into_response(),
            ));
        }
    };
    serde_json::from_slice(&bytes)
        .map(|report| (report, who))
        .map_err(|error| {
            let words = format!("not a report: {}", bounded(&error, ERROR_CHARS));
            Box::new(refused(&words))
        })
}

/// What a row's write answers: 204 when it is kept -- or when the hash is full, which the app can
/// do nothing about --, 503 when Redis failed and the app should try again.
fn kept(put: Option<Put>, now: i64) -> Response {
    match put {
        Some(Put::Stored) => no_content(),
        Some(Put::Full) => {
            warn_full(now);
            no_content()
        }
        None => {
            let mut response = (
                StatusCode::SERVICE_UNAVAILABLE,
                "the numbers aren't kept now",
            )
                .into_response();
            response.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from(UNAVAILABLE_RETRY_AFTER),
            );
            response
        }
    }
}

/// When the last warning that a day's rows are full was logged (Unix seconds): a flood fills the
/// hash and then sends thousands more, and the log needs saying so once a minute.
static LAST_FULL_WARNING: AtomicI64 = AtomicI64::new(0);

fn warn_full(now: i64) {
    let last = LAST_FULL_WARNING.load(Ordering::Relaxed);
    if now - last >= 60
        && LAST_FULL_WARNING
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        warn!("a day's rows are full: reports of installs new to the day are not kept");
    }
}

fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

fn refused(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, message.to_owned()).into_response()
}

fn too_large() -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        format!("a report is at most {} KiB", MAX_USAGE_BODY_BYTES >> 10),
    )
        .into_response()
}

/// 429, the seconds to wait in the message and in `Retry-After`.
fn rate_limited(wait: i64) -> Response {
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        format!("too many reports from this address; try again in {wait} s"),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(wait));
    response
}

/// The service's words for a broken rule.
fn explain(problem: UsageProblem) -> &'static str {
    match problem {
        UsageProblem::Install => "the install's id is not a version 4 UUID",
        UsageProblem::InstalledAfterDay => "the install began after the day of the numbers",
        UsageProblem::Version => "the version is empty, too long or not printable ASCII",
        UsageProblem::Lang => "the language is neither en nor ru",
        UsageProblem::GameMinutes => "more game minutes than a day holds",
        UsageProblem::Counts => "too many counts, or a name or a number out of bounds",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::convert::Infallible;

    use axum::body::Body;
    use axum::http::Method;
    use futures_util::stream;
    use oracle_protocol::{UNINSTALL_PATH, USAGE_PATH, UsageCount};

    use super::*;
    use crate::{Config, owners};

    /// 2026-09-26 12:00 in Moscow.
    const NOON: i64 = 1_790_413_200;
    const INSTALL: &str = "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f";

    fn today() -> Day {
        Day::of(NOON)
    }

    /// The service that has listed the releases `tags`.
    fn app_knowing(tags: &[&str]) -> Arc<App> {
        let app = App::new(Config::default()).unwrap();
        app.releases.listed(&crate::releases::published(tags));
        app
    }

    fn report(day: Day, minutes: u32, counts: &[(&str, u32)]) -> UsageReport {
        UsageReport {
            install: INSTALL.to_owned(),
            installed: today().minus(10),
            day,
            version: "0.2.8".to_owned(),
            lang: "ru".to_owned(),
            game_minutes: minutes,
            counts: counts
                .iter()
                .map(|(name, number)| ((*name).to_owned(), *number))
                .collect(),
        }
    }

    /// A POST of `body` to `uri` from `client`, as the gateway forwards it.
    fn post(uri: &str, body: impl Into<Body>, client: &str) -> Request {
        Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header("x-forwarded-for", client)
            .body(body.into())
            .unwrap()
    }

    fn json(report: &impl serde::Serialize) -> String {
        serde_json::to_string(report).unwrap()
    }

    /// `report` told by `client`; the answer's status.
    async fn told(app: &App, report: &UsageReport, client: &str, now: i64) -> StatusCode {
        take_usage(app, post(USAGE_PATH, json(report), client), now)
            .await
            .status()
    }

    async fn usage_rows(app: &App, day: Day, now: i64) -> Vec<(String, InstallDay)> {
        app.store
            .hash(&Kind::Usage.key(day), now)
            .await
            .unwrap()
            .into_iter()
            .map(|(install, row)| (install, serde_json::from_str(&row).unwrap()))
            .collect()
    }

    #[tokio::test]
    async fn a_report_is_kept_under_its_install_and_day_and_a_later_one_never_takes_a_number_back()
    {
        let app = app_knowing(&["v0.2.8"]);
        let first = report(today(), 95, &[("price_check", 41), ("start", 2)]);
        assert_eq!(
            told(&app, &first, "203.0.113.1", NOON).await,
            StatusCode::NO_CONTENT
        );
        // Told again with the numbers so far, some of them lower -- late, or twice -- and a count
        // the service doesn't know, which a newer app may have.
        let mut second = report(
            today(),
            60,
            &[("price_check", 12), ("link_wiki", 3), ("future_feature", 9)],
        );
        second.lang = "en".to_owned();
        assert_eq!(
            told(&app, &second, "203.0.113.1", NOON + 900).await,
            StatusCode::NO_CONTENT
        );
        let rows = usage_rows(&app, today(), NOON + 900).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, INSTALL);
        assert_eq!(
            rows[0].1,
            InstallDay {
                installed: today().minus(10),
                version: "0.2.8".to_owned(),
                lang: "en".to_owned(),
                game_minutes: 95,
                counts: BTreeMap::from([
                    ("link_wiki".to_owned(), 3),
                    ("price_check".to_owned(), 41),
                    ("start".to_owned(), 2),
                ]),
            }
        );
        // Another day is another row, and another install another one still.
        let yesterday = report(today().minus(1), 30, &[("start", 1)]);
        assert_eq!(
            told(&app, &yesterday, "203.0.113.1", NOON + 1800).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(usage_rows(&app, today().minus(1), NOON).await.len(), 1);
        let mut other = report(today(), 10, &[]);
        other.install = "1f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f".to_owned();
        assert_eq!(
            told(&app, &other, "203.0.113.2", NOON + 1800).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(usage_rows(&app, today(), NOON).await.len(), 2);
        // The hash of a day goes 120 days after the day ends, and not a second before.
        let gone = rows::expires_at(today());
        assert_eq!(gone, today().end() + 120 * Day::SECS);
        assert_eq!(usage_rows(&app, today(), gone - 1).await.len(), 2);
        assert!(usage_rows(&app, today(), gone).await.is_empty());
    }

    #[tokio::test]
    async fn the_version_is_a_published_release_or_other() {
        let app = app_knowing(&["v0.2.8", "v0.2.7"]);
        for (version, kept) in [
            ("0.2.8", "0.2.8"),
            ("0.2.7", "0.2.7"),
            ("0.3.0-dev", "other"),
        ] {
            let mut tells = report(today(), 5, &[]);
            tells.version = version.to_owned();
            assert_eq!(
                told(&app, &tells, "203.0.113.1", NOON).await,
                StatusCode::NO_CONTENT
            );
            assert_eq!(
                usage_rows(&app, today(), NOON).await[0].1.version,
                kept,
                "{version}"
            );
        }
        // Without a release listing, every version is other.
        let dry = App::new(Config::default()).unwrap();
        assert_eq!(
            told(&dry, &report(today(), 5, &[]), "203.0.113.1", NOON).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(usage_rows(&dry, today(), NOON).await[0].1.version, "other");
    }

    #[tokio::test]
    async fn only_a_day_from_a_week_ago_to_tomorrow_is_taken() {
        let app = app_knowing(&[]);
        for (days_ago, status) in [
            (8, StatusCode::BAD_REQUEST),
            (7, StatusCode::NO_CONTENT),
            (1, StatusCode::NO_CONTENT),
            (0, StatusCode::NO_CONTENT),
            (-1, StatusCode::NO_CONTENT),
            (-2, StatusCode::BAD_REQUEST),
            (-400, StatusCode::BAD_REQUEST),
        ] {
            let day = today().minus(days_ago);
            let mut told_of = report(day, 5, &[]);
            told_of.installed = day.minus(3);
            assert_eq!(
                told(&app, &told_of, "203.0.113.1", NOON).await,
                status,
                "{days_ago} days ago"
            );
        }
        // The edge is the Moscow day's, not the clock's hour: a minute before the day turns, and
        // a minute after, the week-old day is still taken, then gone.
        let before = today().end() - 60;
        let late = report(today().minus(7), 5, &[]);
        assert_eq!(
            told(&app, &late, "203.0.113.2", before).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            told(&app, &late, "203.0.113.2", before + 120).await,
            StatusCode::BAD_REQUEST
        );
        assert!(usage_rows(&app, today().minus(8), NOON).await.is_empty());
        assert!(usage_rows(&app, today().minus(-2), NOON).await.is_empty());
        assert_eq!(usage_rows(&app, today().minus(7), NOON).await.len(), 1);
    }

    #[tokio::test]
    async fn a_report_that_breaks_a_rule_or_is_no_report_is_400_and_kept_nowhere() {
        let app = app_knowing(&[]);
        let good = report(today(), 5, &[("price_check", 1)]);
        let mut bad_id = good.clone();
        bad_id.install = bad_id.install.to_uppercase();
        let mut bad_lang = good.clone();
        bad_lang.lang = "de".to_owned();
        let mut bad_minutes = good.clone();
        bad_minutes.game_minutes = 24 * 60 + 1;
        let mut bad_counts = good.clone();
        bad_counts.counts.insert("Bad-Name".to_owned(), 1);
        let mut after_day = good.clone();
        after_day.installed = today().minus(-1);
        for broken in [bad_id, bad_lang, bad_minutes, bad_counts, after_day] {
            assert_eq!(
                told(&app, &broken, "203.0.113.1", NOON).await,
                StatusCode::BAD_REQUEST
            );
        }
        for body in [
            "",
            "not json",
            "{}",
            r#"{"install":"0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f"}"#,
            r#"[1, 2]"#,
            // A date that is none.
            &json(&good).replace(&today().to_string(), "2026-02-30"),
        ] {
            let answer =
                take_usage(&app, post(USAGE_PATH, body.to_owned(), "203.0.113.1"), NOON).await;
            assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{body:?}");
        }
        assert!(usage_rows(&app, today(), NOON).await.is_empty());
        // The body is JSON whatever its Content-Type says.
        let mut request = post(USAGE_PATH, json(&good), "203.0.113.1");
        request
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert_eq!(
            take_usage(&app, request, NOON).await.status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(usage_rows(&app, today(), NOON).await.len(), 1);
    }

    #[tokio::test]
    async fn a_body_over_8_kib_is_413_whether_or_not_it_says_how_long_it_is() {
        let app = app_knowing(&[]);
        let mut big = report(today(), 5, &[]);
        big.version = "9".repeat(40);
        let padded = format!("{} {}", json(&big), " ".repeat(MAX_USAGE_BODY_BYTES));
        assert!(padded.len() > MAX_USAGE_BODY_BYTES);
        // It says: refused before a byte of it is read.
        let mut request = post(USAGE_PATH, padded.clone(), "203.0.113.1");
        request
            .headers_mut()
            .insert(header::CONTENT_LENGTH, HeaderValue::from(padded.len()));
        assert_eq!(
            take_usage(&app, request, NOON).await.status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        // It doesn't (chunked): refused when the chunk that crosses the line arrives.
        let chunks = padded
            .into_bytes()
            .chunks(1000)
            .map(|chunk| Ok::<_, Infallible>(chunk.to_vec()))
            .collect::<Vec<_>>();
        let request = post(
            USAGE_PATH,
            Body::from_stream(stream::iter(chunks)),
            "203.0.113.1",
        );
        assert_eq!(
            take_usage(&app, request, NOON).await.status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
        // A body exactly at the limit is read.
        let json = json(&report(today(), 5, &[]));
        let exact = format!("{json}{}", " ".repeat(MAX_USAGE_BODY_BYTES - json.len()));
        assert_eq!(exact.len(), MAX_USAGE_BODY_BYTES);
        let request = post(USAGE_PATH, exact, "203.0.113.1");
        assert_eq!(
            take_usage(&app, request, NOON).await.status(),
            StatusCode::NO_CONTENT
        );
    }

    #[tokio::test]
    async fn the_owner_is_answered_204_and_nothing_is_kept() {
        let app = app_knowing(&[]);
        assert!(owners::set(&app.store, &["203.0.113.7".to_owned()], NOON).await);
        let tells = report(today(), 5, &[("price_check", 1)]);
        assert_eq!(
            told(&app, &tells, "203.0.113.7", NOON).await,
            StatusCode::NO_CONTENT
        );
        assert!(usage_rows(&app, today(), NOON).await.is_empty());
        // A report that is none is still refused: the owner sees what his app does wrong.
        let answer = take_usage(&app, post(USAGE_PATH, "nonsense", "203.0.113.7"), NOON).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
        // The report took none of the owner's rate limit, and counted as the owner's only.
        let counts = crate::stats::snapshots(&app.store, &[today()], NOON)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(counts.get("owner_request"), 1);
        assert_eq!(
            app.store
                .values(
                    &[limits::telemetry(Telemetry::Usage, "203.0.113.7", NOON)[0]
                        .key
                        .clone()],
                    NOON
                )
                .await,
            Some(vec![0])
        );
        // Another address is kept.
        assert_eq!(
            told(&app, &tells, "203.0.113.8", NOON).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(usage_rows(&app, today(), NOON).await.len(), 1);
    }

    #[tokio::test]
    async fn an_address_that_sends_too_many_is_told_to_wait_and_the_others_are_not() {
        let app = app_knowing(&[]);
        let tells = report(today(), 5, &[]);
        for _ in 0..600 {
            assert_eq!(
                told(&app, &tells, "203.0.113.1", NOON).await,
                StatusCode::NO_CONTENT
            );
        }
        let answer = take_usage(
            &app,
            post(USAGE_PATH, json(&tells), "203.0.113.1"),
            NOON + 60,
        )
        .await;
        assert_eq!(answer.status(), StatusCode::TOO_MANY_REQUESTS);
        // The ten minutes end at 12:10: 540 s after 12:01.
        assert_eq!(answer.headers()[header::RETRY_AFTER], "540");
        assert_eq!(
            told(&app, &tells, "203.0.113.2", NOON + 60).await,
            StatusCode::NO_CONTENT
        );
        // A refused one is not kept either, but the ones before it were.
        assert_eq!(
            told(&app, &tells, "203.0.113.1", NOON + 600).await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(usage_rows(&app, today(), NOON + 600).await.len(), 1);
    }

    fn uninstall_body(version: &str) -> String {
        json(&UninstallReport {
            install: INSTALL.to_owned(),
            installed: today().minus(40),
            version: version.to_owned(),
        })
    }

    async fn uninstalls(app: &App, now: i64) -> Vec<(String, Uninstalled)> {
        app.store
            .hash(&Kind::Uninstall.key(Day::of(now)), now)
            .await
            .unwrap()
            .into_iter()
            .map(|(install, row)| (install, serde_json::from_str(&row).unwrap()))
            .collect()
    }

    #[tokio::test]
    async fn an_uninstall_is_kept_under_the_day_it_was_told() {
        let app = app_knowing(&["v0.2.8"]);
        let answer = take_uninstall(
            &app,
            post(UNINSTALL_PATH, uninstall_body("0.2.8"), "203.0.113.1"),
            NOON,
        )
        .await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            uninstalls(&app, NOON).await,
            vec![(
                INSTALL.to_owned(),
                Uninstalled {
                    installed: today().minus(40),
                    version: "0.2.8".to_owned(),
                }
            )]
        );
        // Told twice, it is one row; a version nobody published is other.
        let again = post(UNINSTALL_PATH, uninstall_body("0.9.9"), "203.0.113.1");
        assert_eq!(
            take_uninstall(&app, again, NOON + 60).await.status(),
            StatusCode::NO_CONTENT
        );
        let rows = uninstalls(&app, NOON).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1.version, "other");
        // The next day is another hash, which goes 120 days after it ends.
        let next = NOON + Day::SECS;
        let request = post(UNINSTALL_PATH, uninstall_body("0.2.8"), "203.0.113.1");
        assert_eq!(
            take_uninstall(&app, request, next).await.status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(uninstalls(&app, next).await.len(), 1);
        let gone = rows::expires_at(today());
        assert!(uninstalls(&app, gone).await.is_empty());
    }

    #[tokio::test]
    async fn an_uninstall_that_is_none_the_owners_and_too_many_are_answered_as_usage_is() {
        let app = app_knowing(&[]);
        assert!(owners::set(&app.store, &["203.0.113.7".to_owned()], NOON).await);
        for body in [
            "".to_owned(),
            "{}".to_owned(),
            uninstall_body("0.2.8").replace(INSTALL, "not-an-id"),
            uninstall_body("0.2.8 beta"),
        ] {
            let answer = take_uninstall(
                &app,
                post(UNINSTALL_PATH, body.clone(), "203.0.113.1"),
                NOON,
            )
            .await;
            assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{body:?}");
        }
        let owner = take_uninstall(
            &app,
            post(UNINSTALL_PATH, uninstall_body("0.2.8"), "203.0.113.7"),
            NOON,
        )
        .await;
        assert_eq!(owner.status(), StatusCode::NO_CONTENT);
        assert!(uninstalls(&app, NOON).await.is_empty());
        let big = format!(
            "{} {}",
            uninstall_body("0.2.8"),
            " ".repeat(MAX_USAGE_BODY_BYTES)
        );
        let answer = take_uninstall(&app, post(UNINSTALL_PATH, big, "203.0.113.1"), NOON).await;
        assert_eq!(answer.status(), StatusCode::PAYLOAD_TOO_LARGE);
        for _ in 0..100 {
            let request = post(UNINSTALL_PATH, uninstall_body("0.2.8"), "203.0.113.2");
            assert_eq!(
                take_uninstall(&app, request, NOON).await.status(),
                StatusCode::NO_CONTENT
            );
        }
        let request = post(UNINSTALL_PATH, uninstall_body("0.2.8"), "203.0.113.2");
        let answer = take_uninstall(&app, request, NOON).await;
        assert_eq!(answer.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(answer.headers().contains_key(header::RETRY_AFTER));
    }

    #[test]
    fn every_count_the_app_may_name_is_one_the_service_keeps() {
        // The closed list is the protocol's: a name on it passes the filter of a row, any other
        // is dropped.
        let mut counts = BTreeMap::new();
        for count in UsageCount::ALL {
            counts.insert(count.name().to_owned(), 1);
        }
        counts.insert("future_feature".to_owned(), 1);
        let mut tells = report(today(), 5, &[]);
        tells.counts = counts;
        let row = InstallDay::of(&tells, Version::bound(None, &[]));
        assert_eq!(row.counts.len(), UsageCount::ALL.len());
        assert!(!row.counts.contains_key("future_feature"));
    }
}
