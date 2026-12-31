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
//! A window takes as many requests as its cap says and restricts the address for the next: five of
//! five, fifteen of fifteen and thirty of thirty were answered as usual on 2026-12-31, and the
//! thirty-first cost half an hour. So the limiter spends a window whole and counts closely:
//!
//! - what the latest answer showed, less the app's own requests that have left the window since;
//! - the requests of others at the player's address -- their browser, another trade tool -- which
//!   show as hits the app didn't make. Another may come at any moment, so while there are any, the
//!   window's last place is left to them;
//! - the app's own requests still under way, which the caller knows of
//!   ([`RateLimiter::required_wait_beside`]).
//!
//! The windows slide, but not by the second: the site forgets a window's requests by whole steps of
//! its own clock ([`step_secs`]), which its answers' `Date` tells. A minute's are forgotten a
//! quarter of it at a time, so what was asked at 12:00:14 is gone at 12:01:00 already.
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
use std::time::{Duration, Instant, UNIX_EPOCH};

use http_client::http::HeaderMap;
use http_client::http::header::{DATE, RETRY_AFTER};

/// How long a refusal (`429`) without a `Retry-After` header holds the next request: the refusal
/// is real even when it says nothing about its length. The trade site's own refusals were always
/// seen to carry one (`retry-after: 259` live 2026-09-22, `600` live 2026-12-16).
const DEFAULT_REFUSAL_WAIT_SECS: u64 = 60;

/// The longest window that takes as many requests from a visitor as from a signed-in player.
/// Answers to both on 2026-12-30: 15 searches a minute either way; then 30 in five minutes against
/// 60, and 300 in six hours against 600. Fetches: 16 in 12 seconds, then 50 in five
/// minutes against 100.
const SAME_FOR_ALL: Duration = Duration::from_secs(60);

/// The rule that counts a signed-in player's requests by their account: an answer showing it was
/// given to one.
const ACCOUNT_RULE: &str = "x-rate-limit-account";

/// The steps of the site's clock by which a window of `period_secs` forgets its requests: those of
/// one step leave together, once the step is a whole period old. Read off the counts in 1,900
/// answers (players' logs, 2026-12-30: steps of these lengths, and of no other, explain them) and
/// foretold right at every edge on 2026-12-31. `None` where they don't tell.
fn step_secs(period_secs: u32) -> Option<u64> {
    match period_secs {
        10 => Some(5),
        60 => Some(15),
        300 => Some(60),
        _ => None,
    }
}

/// How long after a step should have left its window the next request goes: the clocks of the
/// site's servers needn't agree to the tick, and one request too many costs minutes.
const STEP_MARGIN: Duration = Duration::from_millis(300);

/// How long one answer's reading of the site's clock ([`Moment`]) serves, however good it is: two
/// clocks drift apart, by a tenth of a second in this time at worst.
const CLOCK_SERVES: Duration = Duration::from_secs(600);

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
/// Keeps what the latest answer showed and when the app's own requests were answered, and works the
/// wait out when asked: it depends on the requests under way by then. A later response with no
/// rate-limit information at all (a header-less 5xx) leaves what is known as it is.
#[derive(Debug, Clone, Default)]
pub struct RateLimiter {
    /// What the latest response that carried rate-limit information showed; `None` until one has.
    shown: Option<Shown>,
    /// Until when nothing may be sent, whatever the windows show: a refusal's `Retry-After`, a
    /// restriction still to serve, or another family's refusal ([`Self::hold_until`]).
    held_until: Option<Instant>,
    /// When the latest refusal (`429`) this limiter learned of ends; `None` if it never saw one.
    refused_until: Option<Instant>,
    /// When this family's requests were answered, oldest first, as far back as the longest window
    /// reaches: the site counted each no later than that.
    counted: VecDeque<Moment>,
    /// The answer that puts the site's clock the furthest ahead of the app's, hence the closest to
    /// the truth: each is late by its way back and by the fraction of a second a `Date` leaves out.
    clock: Option<Moment>,
    /// The site refused a request though the limiter had let it go. The rest of the run is careful:
    /// no window is spent to its last request or taken to open by the site's steps.
    wary: bool,
}

/// What one answer showed.
#[derive(Debug, Clone)]
struct Shown {
    at: Moment,
    /// Its windows, each with its cap in the policy, if that names one.
    windows: Vec<(RateWindow, Option<u32>)>,
    /// Whether the answer was given to a signed-in player.
    signed_in: bool,
}

/// When an answer came: by the app's clock and, if it said so, by the site's, in unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Moment {
    at: Instant,
    site_secs: Option<u64>,
}

impl RateLimiter {
    /// An empty limiter: nothing has been learned yet, so [`Self::required_wait`] is `None` until
    /// the first response reaches [`Self::record_response`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Learns from one response of this limiter's endpoint family. Call it for EVERY response,
    /// error statuses included, before judging the status: the `429` refusing a request carries
    /// exactly the `Retry-After` the next one has to honour. What a response shows replaces what
    /// an earlier one did -- the server's latest word is authoritative, all-clears included --
    /// while a response carrying no rate-limit information at all only counts as a request made.
    pub fn record_response(&mut self, status: u16, headers: &HeaderMap) {
        self.record_response_at(status, headers, Instant::now());
    }

    fn record_response_at(&mut self, status: u16, headers: &HeaderMap, now: Instant) {
        let answer = Moment {
            at: now,
            site_secs: site_secs(headers),
        };
        self.set_clock(answer);
        self.count(answer);
        let windows = capped_windows(headers);
        let restricted = windows.iter().map(|(window, _)| window.restrict_secs).max();
        let refused =
            (status == 429).then(|| retry_after_secs(headers).unwrap_or(DEFAULT_REFUSAL_WAIT_SECS));
        let held = restricted.map(u64::from).max(refused);
        if let Some(held) = held {
            // `checked_add`: the seconds are server-controlled, and an absurd value must not
            // panic -- it just fails to arm the limiter.
            self.held_until = now
                .checked_add(Duration::from_secs(held))
                .filter(|_| held > 0);
        }
        if refused.is_some() {
            self.refused_until = self.held_until;
            self.wary = true;
        }
        if !windows.is_empty() {
            self.shown = Some(Shown {
                at: answer,
                windows,
                signed_in: headers.contains_key(ACCOUNT_RULE),
            });
        }
    }

    /// A request of this family went out and no answer came back: the site may have counted it.
    pub fn count_unanswered(&mut self) {
        let now = Instant::now();
        let site_secs = self
            .clock
            .and_then(|clock| Some((clock.at, clock.site_secs?)))
            .map(|(at, secs)| secs + now.saturating_duration_since(at).as_secs() + 2);
        self.count(Moment { at: now, site_secs });
    }

    /// Whether a response came since `at`.
    pub fn answered_since(&self, at: Instant) -> bool {
        self.counted.back().is_some_and(|answer| answer.at >= at)
    }

    fn count(&mut self, made: Moment) {
        self.counted.push_back(made);
        let longest = self.shown.iter().flat_map(|shown| &shown.windows);
        if let Some(longest) = longest.map(|(window, _)| window.period()).max() {
            let forgotten = self
                .counted
                .partition_point(|was| made.at.saturating_duration_since(was.at) >= longest);
            self.counted.drain(..forgotten);
        }
    }

    /// Takes `answer`'s reading of the site's clock if it's the closest yet, or the one in use has
    /// served its time.
    fn set_clock(&mut self, answer: Moment) {
        let better = match (self.clock, answer.site_secs) {
            (_, None) => false,
            (None, _) => true,
            (Some(clock), Some(_)) => {
                answer.at.saturating_duration_since(clock.at) >= CLOCK_SERVES
                    || clock.site_reaches(answer) > Some(answer.at)
            }
        };
        if better {
            self.clock = Some(answer);
        }
    }

    /// When a request answered at `made` has left a window of `period_secs`, at the latest.
    fn leaves(&self, made: Moment, period_secs: u32) -> Instant {
        let slid = made.at + Duration::from_secs(period_secs.into());
        let step = step_secs(period_secs).filter(|_| !self.wary);
        let stepped = step.zip(made.site_secs).and_then(|(step, secs)| {
            let gone = Moment {
                at: made.at,
                site_secs: Some(secs - secs % step + u64::from(period_secs)),
            };
            Some(self.clock?.site_reaches(gone)? + STEP_MARGIN)
        });
        stepped.map_or(slid, |stepped| stepped.min(slid))
    }

    /// How long from `now` until the window `shown` showed has room for one more request, `beside`
    /// requests being under way. `cap`: the policy's limit for the window, `None` when it names
    /// none.
    fn wait_for_room(
        &self,
        shown: &Shown,
        (window, cap): (RateWindow, Option<u32>),
        beside: usize,
        now: Instant,
    ) -> Duration {
        let Some(cap) = cap else {
            return Duration::ZERO;
        };
        let leaves = |made: &Moment| self.leaves(*made, window.period_secs);
        let left_by = |at: Instant| self.counted.partition_point(|made| leaves(made) <= at);
        // Of the hits shown, the app's own are those it made by then that hadn't left; the rest
        // are others'. Fewer hits than the app's own prove nothing: of two requests at once, the
        // one counted first may be answered last, and shows itself alone.
        let made = self.counted.partition_point(|made| made.at <= shown.at.at);
        let own = made.saturating_sub(left_by(shown.at.at));
        let others = (window.hits as usize).saturating_sub(own);
        // Now: others' requests may have been made just before the answer, so they leave last.
        let first = left_by(now);
        let own = self.counted.len() - first;
        let others_leave = leaves(&shown.at);
        let others = if others_leave > now { others } else { 0 };
        let spared = usize::from(self.wary || others > 0);
        let over = (own + others + beside + 1 + spared).saturating_sub(cap as usize);
        let room_at = match over {
            0 => return Duration::ZERO,
            over if over <= own => leaves(&self.counted[first + over - 1]),
            over if over <= own + others => others_leave,
            _ => now + window.period(),
        };
        room_at.saturating_duration_since(now)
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
        self.held_until = self.held_until.max(Some(deadline));
    }

    /// How long from now until the next request to this endpoint family is safe; `None` if it
    /// already is, or nothing has been learned yet: the longest of a refusal's or a restriction's
    /// remaining time and, for every window, the time until it has room (`wait_for_room`).
    pub fn required_wait(&self) -> Option<Duration> {
        self.required_wait_beside(0)
    }

    /// [`Self::required_wait`] with `beside` requests of this family sent and not answered yet.
    pub fn required_wait_beside(&self, beside: usize) -> Option<Duration> {
        self.required_wait_at(beside, Instant::now())
    }

    fn required_wait_at(&self, beside: usize, now: Instant) -> Option<Duration> {
        let wait = self.wait(beside, now, |_| true);
        (!wait.is_zero()).then_some(wait)
    }

    /// The wait for the windows `counts` picks, and for what holds the address in any case.
    fn wait(&self, beside: usize, now: Instant, counts: impl Fn(&RateWindow) -> bool) -> Duration {
        let held = self
            .held_until
            .map_or(Duration::ZERO, |until| until.saturating_duration_since(now));
        let windows = self.shown.iter().flat_map(|shown| {
            let windows = shown.windows.iter().filter(|(window, _)| counts(window));
            windows.map(|capped| self.wait_for_room(shown, *capped, beside, now))
        });
        windows.fold(held, Duration::max)
    }

    /// How much of [`Self::required_wait`] signing in to the trade site would spare: what the wait
    /// for a window longer than [`SAME_FOR_ALL`] adds to the others'. Nothing for a player who is
    /// signed in, and nothing of a refusal or a restriction: those are the address's, and signing
    /// in isn't known to lift one.
    pub fn spared_by_sign_in(&self) -> Duration {
        self.spared_by_sign_in_at(Instant::now())
    }

    fn spared_by_sign_in_at(&self, now: Instant) -> Duration {
        if self.shown.as_ref().is_none_or(|shown| shown.signed_in) {
            return Duration::ZERO;
        }
        let signed_in = self.wait(0, now, |window| window.period() <= SAME_FOR_ALL);
        self.wait(0, now, |_| true).saturating_sub(signed_in)
    }

    /// The player signed in: the next request waits only for what the site asks of a signed-in
    /// player too. Its answer shows their windows, which count the visitor's requests as well
    /// (seen in the owner's log, 2026-12-27).
    pub fn sign_in(&mut self) {
        if let Some(shown) = self.shown.as_mut().filter(|shown| !shown.signed_in) {
            shown
                .windows
                .retain(|(window, _)| window.period() <= SAME_FOR_ALL);
        }
    }

    /// Folds in what another copy of this limiter learned: the later answer's windows, the later
    /// of two deadlines and every request of both. Two requests of one family can run at once,
    /// each on its own copy, and the one that finishes last must not erase what the other learned.
    pub fn merge(&mut self, other: &RateLimiter) {
        let shown_at = |limiter: &RateLimiter| limiter.shown.as_ref().map(|shown| shown.at.at);
        if shown_at(other) > shown_at(self) {
            self.shown.clone_from(&other.shown);
        }
        self.held_until = self.held_until.max(other.held_until);
        self.refused_until = self.refused_until.max(other.refused_until);
        self.wary |= other.wary;
        if let Some(clock) = other.clock {
            self.set_clock(clock);
        }
        let mut counted: Vec<Moment> = self.counted.iter().chain(&other.counted).copied().collect();
        counted.sort_unstable_by_key(|made| made.at);
        counted.dedup();
        self.counted = counted.into();
    }
}

impl Moment {
    /// When, by the app's clock, the site's shows what it shows in `then` -- if it shows what this
    /// moment says, or is ahead of it: at the latest, that is.
    fn site_reaches(&self, then: Moment) -> Option<Instant> {
        let (here, there) = (self.site_secs?, then.site_secs?);
        if there >= here {
            self.at.checked_add(Duration::from_secs(there - here))
        } else {
            self.at.checked_sub(Duration::from_secs(here - there))
        }
    }
}

/// A response's `Date` in unix seconds: the site's clock.
fn site_secs(headers: &HeaderMap) -> Option<u64> {
    let date = headers.get(DATE)?.to_str().ok()?;
    let date = httpdate::parse_http_date(date).ok()?;
    Some(date.duration_since(UNIX_EPOCH).ok()?.as_secs())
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
        assert_eq!(limiter.required_wait_at(0, t0), None);

        limiter.record_response_at(200, &HeaderMap::new(), t0);
        assert_eq!(limiter.required_wait_at(0, t0), None);
    }

    #[test]
    fn comfortably_under_every_cap_means_no_wait() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0);
        assert_eq!(limiter.required_wait_at(0, t0), None);
    }

    #[test]
    fn window_at_its_cap_waits_out_the_rest_of_its_period() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // Only the tightest window (5 hits / 10s) is at its cap.
        limiter.record_response_at(200, &search_headers("5:10:0,5:60:0,5:300:0"), t0);
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(10)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(4)), Some(secs(6)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(10)), None);
    }

    #[test]
    fn the_last_place_of_a_window_is_left_to_others_only_where_there_are_any() {
        let t0 = Instant::now();
        // The app alone made all four of the ten seconds' five: the fifth is its own to spend.
        let mut limiter = RateLimiter::new();
        for made in 1..=4 {
            let state = format!("{made}:10:0,{made}:60:0,{made}:300:0");
            limiter.record_response_at(200, &search_headers(&state), t0);
        }
        assert_eq!(limiter.required_wait_at(0, t0), None);
        limiter.record_response_at(200, &search_headers("5:10:0,5:60:0,5:300:0"), t0);
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(10)));

        // The long window (30 hits / 300s) is one hit short, and most hits are the player's
        // browser's: its next could be the one that trips the half-hour restriction.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("1:10:0,3:60:0,29:300:0"), t0);
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(300)));
    }

    #[test]
    fn requests_under_way_take_their_places() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        for made in 1..=3 {
            let state = format!("{made}:10:0,{made}:60:0,{made}:300:0");
            limiter.record_response_at(200, &search_headers(&state), t0 + secs(made));
        }
        let now = t0 + secs(3);
        assert_eq!(limiter.required_wait_at(1, now), None);
        // Two more on their way fill the five: the next goes as the first leaves.
        assert_eq!(limiter.required_wait_at(2, now), Some(secs(8)));
        // Even those that aren't counted yet have to leave before a sixth beyond them goes.
        assert_eq!(limiter.required_wait_at(5, now), Some(secs(10)));
    }

    /// `search_headers` with the `Date` the site's clock showed, `secs` past 12:00:00.
    fn dated(state: &str, secs: u64) -> HeaderMap {
        let noon = 1_798_718_400;
        let mut headers = search_headers(state);
        let date = httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(noon + secs));
        headers.insert(DATE, HeaderValue::from_str(&date).expect("a header value"));
        headers
    }

    #[test]
    fn a_window_opens_by_the_steps_of_the_sites_clock() {
        // The live run of 2026-12-31, fifteen searches within half a minute: the first six were
        // made in the same quarter of the site's minute, and left it together.
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        for (made, at) in (1..=15).zip([3, 5, 7, 9, 11, 14, 16, 18, 20, 22, 24, 26, 28, 31, 33]) {
            let state = format!("2:10:0,{made}:60:0,{made}:300:0");
            limiter.record_response_at(200, &dated(&state, at), t0 + secs(at));
        }
        // 12:01:00, not a minute past the first search at 12:00:03.
        let now = t0 + secs(33);
        let opens = secs(27) + STEP_MARGIN;
        assert_eq!(limiter.required_wait_at(0, now), Some(opens));
        assert_eq!(limiter.required_wait_at(0, now + opens), None);
        // Six places: those under way take them all but one, or all. The seventh search, of
        // 12:00:16, leaves with its own quarter, at 12:01:15.
        let minute = |beside| limiter.wait(beside, now + opens, |window| window.period_secs == 60);
        assert_eq!((minute(5), minute(6)), (secs(0), secs(15)));

        // The site refuses one after all: the rest of the run goes by the plain minute, and leaves
        // every window's last place.
        limiter.record_response_at(429, &refusal_headers(), now + opens);
        let now = now + opens + secs(300);
        for made in 1..=14 {
            let state = format!("2:10:0,{made}:60:0,{made}:300:0");
            limiter.record_response_at(200, &dated(&state, 360 + made), now + secs(made));
        }
        assert_eq!(limiter.required_wait_at(0, now + secs(14)), Some(secs(47)));
    }

    /// The trade site as measured on 2026-12-31: it counts a request in every window by the steps
    /// of its own clock, and one past a cap is the refusal the limiter is there to spare.
    struct Site {
        /// Each window's cap, period and step, in seconds.
        windows: &'static [(usize, u64, u64)],
        /// When each request was counted, in milliseconds of the site's clock.
        counted: Vec<u64>,
    }

    impl Site {
        /// The headers of the answer to a request counted at `at` and answered at `answered`.
        fn answer(&mut self, at: u64, answered: u64) -> HeaderMap {
            self.counted.push(at);
            let (mut policy, mut state) = (Vec::new(), Vec::new());
            for &(cap, period, step) in self.windows {
                let current = at / 1000 / step;
                let counts = |made: &&u64| current - **made / 1000 / step < period / step;
                let hits = self.counted.iter().filter(counts).count();
                assert!(hits <= cap, "request {hits} of {cap} per {period}s");
                policy.push(format!("{cap}:{period}:1800"));
                state.push(format!("{hits}:{period}:0"));
            }
            let mut headers = HeaderMap::new();
            let date = httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_millis(answered));
            for (name, value) in [
                ("x-rate-limit-ip", policy.join(",")),
                ("x-rate-limit-ip-state", state.join(",")),
                ("date", date),
            ] {
                headers.insert(name, value.parse().expect("a header value"));
            }
            headers
        }
    }

    #[test]
    fn a_player_in_a_hurry_gets_all_the_site_takes_and_not_one_more() {
        // Signed in, and not; a quarter of an hour of checks as fast as the limits let them go,
        // now and then two at once.
        const SIGNED_IN: &[(usize, u64, u64)] =
            &[(3, 5, 1), (8, 10, 5), (15, 60, 15), (60, 300, 60)];
        const VISITOR: &[(usize, u64, u64)] = &[(5, 10, 5), (15, 60, 15), (30, 300, 60)];
        for (windows, least) in [(SIGNED_IN, 180), (VISITOR, 90)] {
            for seed in 1..=40_u64 {
                let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let mut upto = |most: u64| {
                    random ^= random << 13;
                    random ^= random >> 7;
                    random ^= random << 17;
                    random % most
                };
                let mut site = Site {
                    windows,
                    counted: Vec::new(),
                };
                // The site's clock when the player starts, apart from theirs by any part of a step.
                let started = 1_798_718_400_000 + upto(300_000);
                let t0 = Instant::now();
                let at = |millis: u64| t0 + Duration::from_millis(millis);
                let mut limiter = RateLimiter::new();
                let mut now = 0;
                while now < 900_000 {
                    if let Some(wait) = limiter.required_wait_at(0, at(now)) {
                        now += wait.as_millis() as u64 + 1;
                        continue;
                    }
                    // Another item checked before the first is answered.
                    let hurried = upto(4) == 0 && limiter.required_wait_at(1, at(now)).is_none();
                    let mut answers = Vec::new();
                    for _ in 0..=u32::from(hurried) {
                        let counted = now + 20 + upto(200);
                        let answered = counted + 20 + upto(500);
                        answers.push((answered + 10 + upto(200), counted, answered));
                    }
                    answers.sort_unstable_by_key(|(_, counted, _)| *counted);
                    let mut answers = answers
                        .into_iter()
                        .map(|(got, counted, answered)| {
                            (got, site.answer(started + counted, started + answered))
                        })
                        .collect::<Vec<_>>();
                    answers.sort_unstable_by_key(|(got, _)| *got);
                    let copies = vec![limiter.clone(); answers.len()];
                    for (nth, ((got, headers), mut copy)) in
                        (0..).zip(answers.into_iter().zip(copies))
                    {
                        // No two answers come at the very same moment.
                        copy.record_response_at(200, &headers, at(got) + Duration::from_nanos(nth));
                        limiter.merge(&copy);
                        now = got;
                    }
                    now += upto(400);
                }
                let made = site.counted.len();
                assert!(made >= least, "seed {seed}: {made} searches");
            }
        }
    }

    #[test]
    fn the_sites_clock_is_told_by_its_promptest_answer() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // 12:00:07.9, a slow answer, read as :07; then one that came as its second began.
        let state = "1:10:0,1:60:0,1:300:0";
        limiter.record_response_at(200, &dated(state, 7), t0);
        limiter.record_response_at(200, &dated(state, 12), t0 + Duration::from_millis(4_100));
        limiter.record_response_at(200, &dated(state, 13), t0 + Duration::from_millis(5_900));
        limiter.record_response_at(
            200,
            &dated("5:10:0,5:60:0,5:300:0", 14),
            t0 + Duration::from_millis(6_100),
        );
        // Ten seconds go by halves: the search of :07 leaves at :15, which by the second answer is
        // 7.1 s from the first. The site shows two hits more than the app made: those leave last.
        let wait = limiter.required_wait_at(0, t0 + Duration::from_millis(6_100));
        assert_eq!(wait, Some(secs(6) + STEP_MARGIN));
    }

    #[test]
    fn a_full_window_opens_as_its_oldest_request_leaves() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // A signed-out player prices a stash tab, a check every five seconds.
        let mut now = t0;
        for made in 1..=28 {
            now = t0 + secs(5 * (made - 1));
            assert_eq!(limiter.required_wait_at(0, now), None, "search {made}");
            let state = format!("2:10:0,{}:60:0,{made}:300:0", made.min(12));
            limiter.record_response_at(200, &search_headers(&state), now);
        }
        // The 30th fills it; the next goes once the first is 300 seconds old.
        for made in [29, 30] {
            now += secs(5);
            assert_eq!(limiter.required_wait_at(0, now), None, "search {made}");
            let state = format!("2:10:0,12:60:0,{made}:300:0");
            limiter.record_response_at(200, &search_headers(&state), now);
        }
        assert_eq!(now, t0 + secs(145));
        assert_eq!(limiter.required_wait_at(0, now), Some(secs(155)));
        now = t0 + secs(300);
        assert_eq!(limiter.required_wait_at(0, now), None);
        // From then on, one check as each of those five seconds apart leaves.
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,30:300:0"), now);
        assert_eq!(limiter.required_wait_at(0, now), Some(secs(5)));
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
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(300)));
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(240));
        assert_eq!(limiter.spared_by_sign_in_at(t0 + secs(100)), secs(200));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(60)));
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(0));

        // A signed-in player's own five minutes: there is nothing more to sign in for.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &account_headers("1:10:0,1:60:0,59:300:0"), t0);
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(0));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(300)));
    }

    #[test]
    fn signing_in_spares_nothing_of_a_refusal() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &refusal_headers(), t0);
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(0));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(259)));

        // Nor of a restriction the site shows on a longer window, or of another family's refusal.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,29:300:120"), t0);
        limiter.hold_until(t0 + secs(200));
        assert_eq!(limiter.spared_by_sign_in_at(t0), secs(100));
        limiter.sign_in();
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(200)));
    }

    #[test]
    fn others_requests_in_a_window_leave_last() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // The player's browser made three of the four: they may be as new as this one.
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0);
        let now = t0 + secs(6);
        limiter.record_response_at(200, &search_headers("4:10:0,4:60:0,4:300:0"), now);
        assert_eq!(limiter.required_wait_at(0, now), Some(secs(4)));
        // Two have to leave, and only one of the app's own is that old.
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(200, &search_headers("5:10:0,5:60:0,5:300:0"), t0);
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(10)));
    }

    #[test]
    fn requests_the_site_has_forgotten_open_no_window_twice() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        for at in [0, 2, 4, 6, 7] {
            limiter.record_response_at(
                200,
                &search_headers("1:10:0,1:60:0,1:300:0"),
                t0 + secs(at),
            );
        }
        // Six made within ten seconds, five of them still counted: the next to leave is the one
        // made at 2, not the forgotten one.
        let now = t0 + secs(8);
        limiter.record_response_at(200, &search_headers("5:10:0,6:60:0,6:300:0"), now);
        assert_eq!(limiter.required_wait_at(0, now), Some(secs(4)));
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
        assert_eq!(limiter.required_wait_at(1, now), Some(secs(3)));
        limiter.record_response_at(200, &search_headers("5:10:0,5:60:0,5:300:0"), now);
        assert_eq!(limiter.required_wait_at(0, now), Some(secs(3)));
        limiter.record_response_at(200, &search_headers("5:10:0,6:60:0,6:300:0"), t0 + secs(10));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(10)), Some(secs(2)));
    }

    #[test]
    fn active_restriction_in_state_is_served_out() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        // Under every cap again, but 37s of a restriction still to serve.
        limiter.record_response_at(200, &search_headers("2:10:37,2:60:0,2:300:0"), t0);
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(37)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(30)), Some(secs(7)));
    }

    #[test]
    fn refusal_retry_after_counts_down_from_receipt() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &refusal_headers(), t0);
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(259)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(200)), Some(secs(59)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(259)), None);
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
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(5)));
    }

    #[test]
    fn latest_rate_limit_information_wins() {
        let t0 = Instant::now();
        let mut limiter = RateLimiter::new();
        limiter.record_response_at(429, &refusal_headers(), t0);

        // A header-less failure says nothing about rate limiting: the restriction stands.
        limiter.record_response_at(502, &HeaderMap::new(), t0 + secs(9));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(9)), Some(secs(250)));

        // A fresh all-clear is the server's latest word, even ahead of the old deadline.
        let all_clear = search_headers("1:10:0,1:60:0,1:300:0");
        limiter.record_response_at(200, &all_clear, t0 + secs(10));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(10)), None);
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
        assert_eq!(search.required_wait_at(0, t0 + secs(9)), Some(secs(250)));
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
        assert_eq!(limiter.required_wait_at(0, t0), Some(secs(60)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(59)), Some(secs(1)));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(60)), None);
        assert_eq!(limiter.refused_until(), Some(t0 + secs(60)));
        // A later all-clear still lifts it.
        limiter.record_response_at(200, &search_headers("1:10:0,1:60:0,1:300:0"), t0 + secs(5));
        assert_eq!(limiter.required_wait_at(0, t0 + secs(5)), None);
    }
}
