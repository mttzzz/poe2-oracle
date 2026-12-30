//! Per-endpoint-family request-rate limiter for PoE2 trade API responses. Header format verified
//! live (2026-09-22) against the real search endpoint: `X-Rate-Limit-<Rules>` (e.g.
//! `x-rate-limit-ip: 5:10:60,15:60:300,30:300:1800`, comma-separated
//! `<hits>:<period_secs>:<restrict_secs>` triples -- the POLICY) paired with
//! `X-Rate-Limit-<Rules>-State` (e.g. `x-rate-limit-ip-state: 1:10:0,1:60:0,1:300:0`,
//! comma-separated `<current_hits>:<period_secs>:<restricted_secs_remaining>` triples -- the
//! CURRENT STATE, whose trailing field is nonzero only while actively restricted). A request made
//! during a restriction is refused with `429` and `retry-after: <secs>` -- and, verified live the
//! same day, no `X-Rate-Limit-*` headers at all, so that `Retry-After` is the refusal's only
//! timing signal.
//!
//! The windows slide: a request leaves one no later than its period after it was made, and often
//! sooner, as the site keeps the older ones in coarse steps (seen in 1100 answers in players' logs,
//! 2026-12-30: a 300-second window forgot requests 245 to 300 seconds old). So a full window opens
//! again as its oldest request leaves, which the limiter tells by the times of the app's own.
//!
//! A signed-in player's requests are counted by the same windows of their address and by the
//! account's, and the longer windows take more of them ([`SAME_FOR_ALL`]). So the limiter knows two
//! waits: the one the next request has to sit out, and what would be left of it after signing in
//! ([`RateLimiter::spared_by_sign_in`]).
//!
//! UI/runtime-agnostic per this crate's module doc comment: [`RateLimiter::required_wait`] only
//! says how long to hold off. Sleeping -- and telling the user why -- is the caller's job, on
//! whatever executor it owns.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use http_client::http::{HeaderMap, header::RETRY_AFTER};

/// How long a refusal (`429`) without a `Retry-After` header holds the next request: the refusal
/// is real even when it says nothing about its length. The trade site's own refusals were always
/// seen to carry one (`retry-after: 259` live 2026-09-22, `600` live 2026-12-16).
const DEFAULT_REFUSAL_WAIT_SECS: u64 = 60;

/// The longest window that takes as many requests from a visitor as from a signed-in player.
/// Answers to both on 2026-12-30: 15 searches a minute either way; then 30 in five minutes against
/// 60, and 300 in six hours against 600 in three. Fetches: 16 in 12 seconds, then 50 in five
/// minutes against 100.
const SAME_FOR_ALL: Duration = Duration::from_secs(60);

/// The rule that counts a signed-in player's requests by their account: an answer showing it was
/// given to one.
const ACCOUNT_RULE: &str = "x-rate-limit-account";

/// One `<hits>:<period_secs>:<restrict_secs>` triple, the format both headers share. In a policy
/// header: at most `hits` requests per rolling `period_secs`-second window, exceeding which
/// restricts the caller for `restrict_secs` seconds. In a `-State` header: `hits` requests made
/// in the current `period_secs` window, and `restrict_secs` of an active restriction still to
/// serve (`0` when unrestricted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RateWindow {
    hits: u32,
    period_secs: u32,
    restrict_secs: u32,
}

impl RateWindow {
    fn period(&self) -> Duration {
        Duration::from_secs(self.period_secs.into())
    }
}

/// Tracks when one PoE2 trade API endpoint family may next be called. Search/fetch/exchange each
/// have their own independent policy (verified live: 5 req/10s tightest for search, 12 req/4s
/// tightest for fetch, 5 req/15s tightest for exchange), so callers own one `RateLimiter` per
/// family, never a shared instance -- but a refusal restricts the whole IP, not its family alone
/// (see [`Self::refused_until`]).
///
/// Keeps the resulting deadline rather than the raw policy/state: every constraint one response
/// carries counts down from the same moment, so together they pin a single instant -- and a later
/// response with no rate-limit information at all (a header-less 5xx) leaves that instant as it
/// is, instead of re-anchoring stale state to a newer timestamp.
#[derive(Debug, Clone, Default)]
pub struct RateLimiter {
    /// When the next request becomes safe, per the latest response that carried rate-limit
    /// information; `None` until one has.
    ready_at: Option<Instant>,
    /// When it would be once the player signs in: no later than `ready_at`, and the same for one
    /// who is signed in.
    ready_signed_in: Option<Instant>,
    /// When the latest refusal (`429`) this limiter learned of ends; `None` if it never saw one.
    refused_until: Option<Instant>,
    /// When the answers to this family's requests came, oldest first, as far back as the longest
    /// window reaches: the site counted each request no later than that.
    counted: VecDeque<Instant>,
}

impl RateLimiter {
    /// An empty limiter: nothing has been learned yet, so [`Self::required_wait`] is `None` until
    /// the first response reaches [`Self::record_response`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Learns from one response of this limiter's endpoint family. Call it for EVERY response,
    /// error statuses included, before judging the status: the `429` refusing a request carries
    /// exactly the `Retry-After` the next one has to honour. The wait a response implies (see
    /// [`Self::required_wait`]) replaces whatever an earlier one implied -- the server's latest
    /// word is authoritative, all-clears included -- while a response carrying no rate-limit
    /// information at all leaves the known wait untouched.
    pub fn record_response(&mut self, status: u16, headers: &HeaderMap) {
        self.record_response_at(status, headers, Instant::now());
    }

    fn record_response_at(&mut self, status: u16, headers: &HeaderMap, now: Instant) {
        let windows = capped_windows(headers);
        if let Some(longest) = windows.iter().map(|(window, _)| window.period()).max() {
            // An answer that shows the windows counts its request in them.
            self.counted.push_back(now);
            let forgotten = self.counted_since(longest, now);
            self.counted.drain(..forgotten);
        }
        let refusal = (status == 429).then(|| {
            Duration::from_secs(retry_after_secs(headers).unwrap_or(DEFAULT_REFUSAL_WAIT_SECS))
        });
        let signed_in = headers.contains_key(ACCOUNT_RULE);
        let mut wait = refusal;
        let mut wait_signed_in = refusal;
        for (window, cap) in &windows {
            let restricted = Duration::from_secs(window.restrict_secs.into());
            let room = self.wait_for_room(window, *cap, now).max(restricted);
            wait = wait.max(Some(room));
            // A restriction already earned is the address's: signing in isn't known to lift it.
            let same = signed_in || window.period() <= SAME_FOR_ALL;
            wait_signed_in = wait_signed_in.max(Some(if same { room } else { restricted }));
        }
        if let (Some(wait), Some(wait_signed_in)) = (wait, wait_signed_in) {
            // `checked_add`: the seconds are server-controlled, and an absurd value must not
            // panic -- it just fails to arm the limiter.
            self.ready_at = now.checked_add(wait);
            self.ready_signed_in = now.checked_add(wait_signed_in);
            if status == 429 {
                self.refused_until = self.ready_at;
            }
        }
    }

    /// The place in `counted` of the oldest request a window of `period` may still count at `now`.
    fn counted_since(&self, period: Duration, now: Instant) -> usize {
        self.counted
            .partition_point(|at| now.saturating_duration_since(*at) >= period)
    }

    /// How long from `now`, when the site showed `window`, until it has room for one more request.
    /// `cap`: the policy's limit for the window, `None` when it names none.
    fn wait_for_room(&self, window: &RateWindow, cap: Option<u32>, now: Instant) -> Duration {
        // One short of a cap already waits. A steady run of checks drew a 429 and a ten-minute
        // lockout on 2026-09-23 while stopping only AT the cap: that leaves no room for the
        // requests the state doesn't show yet -- another tool on the same IP, or a request of this
        // app's still in flight -- and a window's overrun costs minutes.
        let over = cap.map_or(0, |cap| (window.hits + 2).saturating_sub(cap));
        if over == 0 {
            return Duration::ZERO;
        }
        // Room comes as the `over` oldest requests leave. The app knows when its own do; those of
        // others on the same IP may have been made just now, so they leave last. And when it made
        // more than the site counts, the site has forgotten its oldest.
        let period = window.period();
        let first = self.counted_since(period, now);
        let own = self.counted.len() - first;
        let forgotten = own.saturating_sub(window.hits as usize);
        self.counted
            .get(first + forgotten + over as usize - 1)
            .map_or(period, |at| period - now.saturating_duration_since(*at))
    }

    /// When the latest refusal this limiter learned of ends. A refusal restricts the player's
    /// whole IP, not this family alone -- live 2026-09-23 a refused fetch was followed nine seconds
    /// later by a refused search -- so the caller holds every family until then
    /// ([`Self::hold_until`]) instead of spending the other families' requests on more refusals.
    pub fn refused_until(&self) -> Option<Instant> {
        self.refused_until
    }

    /// Holds this family's next request until `deadline` at the earliest: another family's
    /// refusal (see [`Self::refused_until`]).
    pub fn hold_until(&mut self, deadline: Instant) {
        self.ready_at = self.ready_at.max(Some(deadline));
        self.ready_signed_in = self.ready_signed_in.max(Some(deadline));
    }

    /// How long from now until the next request to this endpoint family is safe; `None` if it
    /// already is, or nothing has been learned yet. The latest response's wait is the largest of:
    /// an active restriction's remaining seconds (a `-State` triple's trailing field, or a `429`'s
    /// `Retry-After`), and, for every window its state shows one short of the policy's cap or
    /// fuller, the time until enough of its requests leave it (`wait_for_room`) -- one too many
    /// earns a far longer restriction. Time elapsed since that response is subtracted.
    pub fn required_wait(&self) -> Option<Duration> {
        self.required_wait_at(Instant::now())
    }

    fn required_wait_at(&self, now: Instant) -> Option<Duration> {
        let wait = self.ready_at?.checked_duration_since(now)?;
        (!wait.is_zero()).then_some(wait)
    }

    /// How much of [`Self::required_wait`] signing in to the trade site would spare: what the wait
    /// for a window longer than [`SAME_FOR_ALL`] adds to the others'. Nothing for a player who is
    /// signed in, and nothing of a refusal.
    pub fn spared_by_sign_in(&self) -> Duration {
        self.spared_by_sign_in_at(Instant::now())
    }

    fn spared_by_sign_in_at(&self, now: Instant) -> Duration {
        let left = |ready: Option<Instant>| {
            ready.map_or(Duration::ZERO, |at| at.saturating_duration_since(now))
        };
        left(self.ready_at).saturating_sub(left(self.ready_signed_in))
    }

    /// The player signed in: the next request waits only for what the site asks of a signed-in
    /// player too. Its answer shows their windows, which count the visitor's requests as well
    /// (seen in the owner's log, 2026-12-27).
    pub fn sign_in(&mut self) {
        self.ready_at = self.ready_signed_in;
    }

    /// Folds in what another copy of this limiter learned, keeping the later of the two
    /// deadlines and every request of both: two requests of one family can run at once, each on
    /// its own copy, and the one that finishes last must not erase a restriction the other just
    /// learned.
    pub fn merge(&mut self, other: &RateLimiter) {
        self.ready_at = self.ready_at.max(other.ready_at);
        self.ready_signed_in = self.ready_signed_in.max(other.ready_signed_in);
        self.refused_until = self.refused_until.max(other.refused_until);
        let mut counted: Vec<Instant> =
            self.counted.iter().chain(&other.counted).copied().collect();
        counted.sort_unstable();
        counted.dedup();
        self.counted = counted.into();
    }
}

/// Every window one response shows, each with its cap in the policy, if that names one. Every rule
/// family counts -- each restricts independently (e.g. `ip` and `account`). A policy/state pair
/// this crate fails to parse is skipped, not treated as an error: rate limiting is a best-effort
/// courtesy to the trade API, not a correctness requirement.
fn capped_windows(headers: &HeaderMap) -> Vec<(RateWindow, Option<u32>)> {
    let mut windows = Vec::new();
    // Header names arrive already lowercased -- `http`'s `HeaderName` normalizes on construction
    // -- so matching needs no case-folding even though HTTP header names are case-insensitive.
    for (name, value) in headers {
        let Some(family) = name.as_str().strip_suffix("-state") else {
            continue;
        };
        if !family.starts_with("x-rate-limit-") {
            continue;
        }
        let Some(policy) = headers
            .get(family)
            .and_then(|policy| policy.to_str().ok())
            .and_then(parse_windows)
        else {
            continue;
        };
        let Some(state) = value.to_str().ok().and_then(parse_windows) else {
            continue;
        };
        windows.extend(state.into_iter().map(|window| {
            let cap = policy
                .iter()
                .find(|cap| cap.period_secs == window.period_secs)
                .map(|cap| cap.hits);
            (window, cap)
        }));
    }
    windows
}

/// A response's `Retry-After` header as whole seconds -- the only form the trade API was seen to
/// send (`retry-after: 259`, verified live 2026-09-22); the HTTP-date form is not parsed. Shared
/// with `TradeApiError`, which reports it for any refusal.
pub(crate) fn retry_after_secs(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
}

/// The rate-limit headers of one response, compactly, for the log: each rule family's windows as
/// `hits/cap per period` -- `ip 2/5 per 10s, 6/15 per 60s, 11/30 per 300s, 80/600 per 21600s` --
/// with any restriction still to serve, and a refusal's `Retry-After`. The trade site counts every
/// request from the player's IP, their browser's included, and only these headers show how close
/// a lockout was. `None` for a response carrying none of them.
pub fn describe_limits(headers: &HeaderMap) -> Option<String> {
    let mut parts = Vec::new();
    for (name, value) in headers {
        let Some(family) = name.as_str().strip_suffix("-state") else {
            continue;
        };
        let Some(rule) = family.strip_prefix("x-rate-limit-") else {
            continue;
        };
        let policy = headers
            .get(family)
            .and_then(|policy| policy.to_str().ok())
            .and_then(parse_windows)
            .unwrap_or_default();
        let Some(state) = value.to_str().ok().and_then(parse_windows) else {
            continue;
        };
        let windows: Vec<String> = state
            .iter()
            .map(|window| {
                let cap = policy
                    .iter()
                    .find(|cap| cap.period_secs == window.period_secs)
                    .map_or_else(|| "?".to_owned(), |cap| cap.hits.to_string());
                let restricted = match window.restrict_secs {
                    0 => String::new(),
                    secs => format!(" restricted {secs}s"),
                };
                format!(
                    "{}/{cap} per {}s{restricted}",
                    window.hits, window.period_secs
                )
            })
            .collect();
        parts.push(format!("{rule} {}", windows.join(", ")));
    }
    parts.extend(retry_after_secs(headers).map(|secs| format!("retry after {secs}s")));
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Parses a policy or state header value's comma-separated triples (see [`RateWindow`]). `None`
/// if any triple is malformed.
fn parse_windows(value: &str) -> Option<Vec<RateWindow>> {
    value.split(',').map(parse_window).collect()
}

fn parse_window(triple: &str) -> Option<RateWindow> {
    let mut parts = triple.trim().split(':');
    let hits = parts.next()?.parse().ok()?;
    let period_secs = parts.next()?.parse().ok()?;
    let restrict_secs = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(RateWindow {
        hits,
        period_secs,
        restrict_secs,
    })
}

#[cfg(test)]
mod tests {
    use http_client::http::HeaderValue;

    use super::*;

    /// The `x-rate-limit-ip` policy captured live (2026-09-22) against the real search endpoint,
    /// paired with `state` as its `-state` header.
    fn search_headers(state: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-rate-limit-ip",
            HeaderValue::from_static("5:10:60,15:60:300,30:300:1800"),
        );
        headers.insert(
            "x-rate-limit-ip-state",
            HeaderValue::from_str(state).expect("a header value"),
        );
        headers
    }

    /// The live 429 refusal (2026-09-22): `retry-after` plus generic Cloudflare headers, and no
    /// `x-rate-limit-*` headers at all.
    fn refusal_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("259"));
        headers.insert("server", HeaderValue::from_static("cloudflare"));
        headers
    }

    fn secs(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    #[test]
    fn nothing_learned_means_no_wait() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        assert_eq!(limiter.required_wait_at(t0), None);

        limiter.record_response_at(200, &HeaderMap::new(), t0);
        assert_eq!(limiter.required_wait_at(t0), None);
    }

    #[test]
    fn comfortably_under_every_cap_means_no_wait() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0);
        assert_eq!(limiter.required_wait_at(t0), None);
    }

    #[test]
    fn window_at_its_cap_waits_out_the_rest_of_its_period() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // Only the tightest window (5 hits / 10s) is at its cap.
        limiter.record_response_at(200, &search_headers("5:10:0,5:60:0,5:300:0"), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(10)));
        assert_eq!(limiter.required_wait_at(t0 + secs(4)), Some(secs(6)));
        assert_eq!(limiter.required_wait_at(t0 + secs(10)), None);
    }

    #[test]
    fn one_short_of_a_cap_already_waits() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // The long window (30 hits / 300s) is one hit short: the next request could be the one
        // that trips its half-hour restriction.
        limiter.record_response_at(200, &search_headers("1:10:0,3:60:0,29:300:0"), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(300)));
    }

    #[test]
    fn a_full_window_opens_as_its_oldest_request_leaves() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // A signed-out player prices a stash tab, a check every five seconds.
        let mut now = t0;
        for made in 1..=28 {
            now = t0 + secs(5 * (made - 1));
            assert_eq!(limiter.required_wait_at(now), None, "search {made}");
            let state = format!("2:10:0,{}:60:0,{made}:300:0", made.min(12));
            limiter.record_response_at(200, &search_headers(&state), now);
        }
        // The 29th leaves room for one more; the next goes once the first is 300 seconds old.
        now += secs(5);
        limiter.record_response_at(200, &search_headers("2:10:0,12:60:0,29:300:0"), now);
        assert_eq!(now, t0 + secs(140));
        assert_eq!(limiter.required_wait_at(now), Some(secs(160)));
        now = t0 + secs(300);
        assert_eq!(limiter.required_wait_at(now), None);
        // From then on, one check as each of those five seconds apart leaves.
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,29:300:0"), now);
        assert_eq!(limiter.required_wait_at(now), Some(secs(5)));
    }

    /// `search_headers` as a signed-in player's search gets them (live 2026-12-27): the account's
    /// rule beside the address's, whose longer windows take twice as many.
    fn account_headers(state: &str) -> HeaderMap {
        let mut headers = search_headers(state);
        headers.insert(
            "x-rate-limit-ip",
            HeaderValue::from_static("8:10:60,15:60:120,60:300:1800"),
        );
        headers.insert("x-rate-limit-account", HeaderValue::from_static("3:5:60"));
        headers.insert(
            "x-rate-limit-account-state",
            HeaderValue::from_static("1:5:0"),
        );
        headers
    }

    #[test]
    fn signing_in_spares_the_wait_for_the_longer_windows() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // A visitor's five minutes are full; so is the minute, which a signed-in player shares.
        limiter.record_response_at(200, &search_headers("1:10:0,14:60:0,29:300:0"), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(300)));
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(240));
        assert_eq!(limiter.spared_by_sign_in_at(t0 + secs(100)), secs(200));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(t0), Some(secs(60)));
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(0));

        // A signed-in player's own five minutes: there is nothing more to sign in for.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &account_headers("1:10:0,1:60:0,59:300:0"), t0);
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(0));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(t0), Some(secs(300)));
    }

    #[test]
    fn signing_in_spares_nothing_of_a_refusal() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &refusal_headers(), t0);
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(0));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(t0), Some(secs(259)));

        // Nor of a restriction the site shows on a longer window, or of another family's refusal.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,29:300:120"), t0);
        limiter.hold_until(t0 + secs(200));
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(100));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(t0), Some(secs(200)));
    }

    #[test]
    fn others_requests_in_a_window_leave_last() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // The player's browser made three of the four: they may be as new as this one.
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0);
        let now = t0 + secs(6);
        limiter.record_response_at(200, &search_headers("4:10:0,4:60:0,4:300:0"), now);
        assert_eq!(limiter.required_wait_at(now), Some(secs(4)));
        // Two have to leave, and only one of the app's own is that old.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("5:10:0,5:60:0,5:300:0"), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(10)));
    }

    #[test]
    fn requests_the_site_has_forgotten_dont_open_a_window_again() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        for at in [0, 2, 4, 6] {
            limiter.record_response_at(
                200,
                &search_headers("1:10:0,1:60:0,1:300:0"),
                t0 + secs(at),
            );
        }
        // Five made within ten seconds, four of them still counted: the next to leave is the one
        // made at 2, not the forgotten one.
        let now = t0 + secs(8);
        limiter.record_response_at(200, &search_headers("4:10:0,5:60:0,5:300:0"), now);
        assert_eq!(limiter.required_wait_at(now), Some(secs(4)));
    }

    #[test]
    fn requests_of_two_copies_are_all_remembered() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0);
        let (mut one, mut other) = (limiter.clone(), limiter.clone());
        other.record_response_at(200, &search_headers("3:10:0,3:60:0,3:300:0"), t0 + secs(3));
        one.record_response_at(200, &search_headers("2:10:0,2:60:0,2:300:0"), t0 + secs(2));
        limiter.merge(&other);
        limiter.merge(&one);
        let now = t0 + secs(7);
        limiter.record_response_at(200, &search_headers("4:10:0,4:60:0,4:300:0"), now);
        assert_eq!(limiter.required_wait_at(now), Some(secs(3)));
        limiter.record_response_at(200, &search_headers("4:10:0,5:60:0,5:300:0"), t0 + secs(10));
        assert_eq!(limiter.required_wait_at(t0 + secs(10)), Some(secs(2)));
    }

    #[test]
    fn active_restriction_in_state_is_served_out() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // Under every cap again, but 37s of a restriction still to serve.
        limiter.record_response_at(200, &search_headers("2:10:37,2:60:0,2:300:0"), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(37)));
        assert_eq!(limiter.required_wait_at(t0 + secs(30)), Some(secs(7)));
    }

    #[test]
    fn refusal_retry_after_counts_down_from_receipt() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &refusal_headers(), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(259)));
        assert_eq!(limiter.required_wait_at(t0 + secs(200)), Some(secs(59)));
        assert_eq!(limiter.required_wait_at(t0 + secs(259)), None);
    }

    #[test]
    fn every_rule_family_counts() {
        let t0 = Instant::now();
        // The capped family comes first: whichever family is read last must not decide alone.
        let mut headers = HeaderMap::new();
        headers.insert("x-rate-limit-account", HeaderValue::from_static("3:5:60"));
        headers.insert(
            "x-rate-limit-account-state",
            HeaderValue::from_static("3:5:0"),
        );
        headers.extend(search_headers("1:10:0,1:60:0,1:300:0"));
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &headers, t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(5)));
    }

    #[test]
    fn latest_rate_limit_information_wins() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &refusal_headers(), t0);

        // A header-less failure says nothing about rate limiting: the restriction stands.
        limiter.record_response_at(502, &HeaderMap::new(), t0 + secs(9));
        assert_eq!(limiter.required_wait_at(t0 + secs(9)), Some(secs(250)));

        // A fresh all-clear is the server's latest word, even ahead of the old deadline.
        let all_clear = search_headers("1:10:0,1:60:0,1:300:0");
        limiter.record_response_at(200, &all_clear, t0 + secs(10));
        assert_eq!(limiter.required_wait_at(t0 + secs(10)), None);
    }

    #[test]
    fn a_refusal_is_the_deadline_every_family_holds_to() {
        let t0 = Instant::now();
        let mut fetch = RateLimiter::new();
        fetch.record_response_at(429, &refusal_headers(), t0);
        let mut search = RateLimiter::new();
        search.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0);
        assert_eq!(search.refused_until(), None, "an all-clear is no refusal");

        search.hold_until(fetch.refused_until().expect("the 429 is remembered"));
        assert_eq!(search.required_wait_at(t0 + secs(9)), Some(secs(250)));
        // A copy merged back keeps the refusal, so it reaches the other families from there too.
        let mut merged = RateLimiter::new();
        merged.merge(&fetch);
        assert_eq!(merged.refused_until(), fetch.refused_until());
    }

    #[test]
    fn limits_read_as_hits_of_cap_per_window() {
        let mut headers = search_headers("2:10:0,6:60:0,30:300:1800");
        headers.insert("x-rate-limit-rules", HeaderValue::from_static("Ip"));
        assert_eq!(
            describe_limits(&headers).as_deref(),
            Some("ip 2/5 per 10s, 6/15 per 60s, 30/30 per 300s restricted 1800s")
        );
        assert_eq!(
            describe_limits(&refusal_headers()).as_deref(),
            Some("retry after 259s")
        );
        assert_eq!(describe_limits(&HeaderMap::new()), None);
    }

    #[test]
    fn malformed_triples_fail_to_parse() {
        assert_eq!(parse_windows("5:10:60,not-a-triple"), None);
        assert_eq!(parse_windows("1:10:0,1:60"), None);
    }

    #[test]
    fn a_refusal_without_retry_after_still_holds_the_next_request() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &HeaderMap::new(), t0);
        assert_eq!(limiter.required_wait_at(t0), Some(secs(60)));
        assert_eq!(limiter.required_wait_at(t0 + secs(59)), Some(secs(1)));
        assert_eq!(limiter.required_wait_at(t0 + secs(60)), None);
        assert_eq!(limiter.refused_until(), Some(t0 + secs(60)));
        // A later all-clear still lifts it.
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0 + secs(5));
        assert_eq!(limiter.required_wait_at(t0 + secs(5)), None);
    }
}
