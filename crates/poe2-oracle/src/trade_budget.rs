//! How a price check spends the trade API's request limits: one `RateLimiter` per endpoint family
//! the site limits on its own (`Endpoint`), and what the next request does about the wait the
//! site's answers ask for -- go, sit it out, or stop (`Budget::hold`). The app never spaces
//! requests out on its own: a request goes out at once and pauses only when the site says so --
//! in a response's rate-limit headers, or by refusing the request with a `429` and its
//! `Retry-After`, which is then waited out and the request sent again by itself. What the site
//! takes is spent to the last request; those still under way are kept count of here.
//! `price_check` sends the requests, waits and tells the player why; the rules are here, plain
//! data, so that their tests run on every target.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use trade_client::rate_limit::RateLimiter;

/// Up to 10 listings per `fetch` request -- the trade API's own per-request limit -- and one
/// request per search. EE2 fetches a second page (listings 10-20, `trade-api.ts`), but two
/// fetches a check made fetches the tighter budget (50 per 5 minutes is 25 checks, against 30
/// searches), shared with the player's browser on the same IP: a refused fetch locked the owner
/// out for ten minutes on 2026-09-23. The ten cheapest listings already show the price, and a
/// check spends no request beyond that one search and one fetch.
pub const FETCH_PAGE_SIZE: usize = 10;
pub const FETCH_PAGES: usize = 1;

/// Longest wait a request sits out, counting down in the panel, and then goes out (or goes out
/// again after a refusal): long enough for the ten-minute refusal (`Retry-After: 600`) the trade
/// site gives an address that brings it too many new visitors, as other tools on it may
/// (`crate::session`). A longer wait stops the request with when to try again.
pub const MAX_HOLD_WAIT: Duration = Duration::from_secs(900);

/// How many times one request is sent again after the site refused it (`send_when_allowed` in
/// `price_check`): it waits the site's own wait out and tries again, but a request refused again
/// and again ends in the message that says when to try again, not in another wait.
pub const MAX_REFUSALS: u32 = 2;

/// The least signing in has to spare of a wait for the panel to offer it there: a shorter one is
/// over before the player gets to the button.
pub const WORTH_SIGNING_IN: Duration = Duration::from_secs(10);

/// The shortest wait the panel says anything of: a shorter one passes as part of the search, which
/// takes most of a second itself.
pub const WORTH_SAYING: Duration = Duration::from_secs(2);

/// How long a request sent is taken for one under way: past the HTTP client's own timeout
/// (`app::READ_TIMEOUT`) no answer comes.
const UNDER_WAY: Duration = Duration::from_secs(60);

/// The trade API's endpoint families, each under a rate-limit policy of its own: one
/// `RateLimiter` each, indexing `Budget::limiters`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Search,
    Fetch,
    /// The trade site's own buttons on a listing (`trade_client::whisper`).
    Whisper,
}

/// A request the app stops before sending (`Hold::Stop`): the wait the site's answers ask for
/// outlasts what a request sits out. `refused`: the site itself restricted the IP (a `429`, on
/// any endpoint); otherwise a published window's wait was the long one. `sign_in` as in [`Held`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitedFor {
    pub wait: Duration,
    pub refused: bool,
    pub sign_in: bool,
}

impl std::fmt::Display for RateLimitedFor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let why = if self.refused { "refused" } else { "held back" };
        write!(
            f,
            "trade API rate limit ({why}): {}s left",
            self.wait.as_secs()
        )
    }
}

impl std::error::Error for RateLimitedFor {}

/// A wait a request sits out (`Hold::Wait`): the site's answers ask for it -- a full window, an
/// active restriction, or a refusal's `Retry-After`. `sign_in`: the player
/// isn't signed in, and signing in would spare enough of the wait to be worth offering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub wait: Duration,
    pub sign_in: bool,
}

/// What the next request does about the trade API's limits (`Budget::hold`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Go,
    Wait(Held),
    Stop(RateLimitedFor),
}

/// The trade API's limits as the price check spends them.
#[derive(Debug, Clone, Default)]
pub struct Budget {
    /// One per `Endpoint`, indexed by it.
    limiters: [RateLimiter; 3],
    /// When each family's requests that aren't answered yet went out, oldest first: the site may
    /// have counted them already, and no answer has shown it.
    under_way: [VecDeque<Instant>; 3],
}

impl Budget {
    /// What the next request to `endpoint` does: go now, when nothing learned from the site
    /// stands in its way; wait as long as its family's latest answer and the requests under way ask
    /// (`RateLimiter::required_wait_beside`); or stop, when that wait is longer than a request sits
    /// out (`MAX_HOLD_WAIT`).
    pub fn hold(&self, endpoint: Endpoint) -> Hold {
        let limiter = &self.limiters[endpoint as usize];
        let now = Instant::now();
        let beside = self.under_way[endpoint as usize]
            .iter()
            .filter(|sent| now.saturating_duration_since(**sent) < UNDER_WAY)
            .count();
        let Some(wait) = limiter.required_wait_beside(beside) else {
            return Hold::Go;
        };
        let sign_in = limiter.spared_by_sign_in() >= WORTH_SIGNING_IN;
        let refused = self
            .limiters
            .iter()
            .any(|limiter| limiter.refused_until().is_some_and(|until| until > now));
        if wait > MAX_HOLD_WAIT {
            return Hold::Stop(RateLimitedFor {
                wait,
                refused,
                sign_in,
            });
        }
        Hold::Wait(Held { wait, sign_in })
    }

    /// The player signed in, and the site takes more requests from them: what held only a
    /// visitor's back is forgotten (`RateLimiter::sign_in`).
    pub fn sign_in(&mut self) {
        for limiter in &mut self.limiters {
            limiter.sign_in();
        }
    }

    /// A request to `endpoint` goes out now: it gets a copy of its family's limiter, which the
    /// network call teaches the response's limits outside any borrow of the app and `learn`
    /// merges back.
    pub fn spend(&mut self, endpoint: Endpoint) -> RateLimiter {
        self.under_way[endpoint as usize].push_back(Instant::now());
        self.limiters[endpoint as usize].clone()
    }

    /// The published limits of `endpoint`'s family as last learned.
    pub fn limiter(&self, endpoint: Endpoint) -> &RateLimiter {
        &self.limiters[endpoint as usize]
    }

    /// Merges a request's limiter copy back: concurrent requests each work on their own copy, and
    /// the last to finish must not erase a restriction another one just learned. A refusal holds
    /// every endpoint, not only the refused one: the trade API restricts the whole IP then
    /// (`RateLimiter::refused_until`), and a request sent anyway only earns another refusal.
    pub fn learn(&mut self, endpoint: Endpoint, limiter: &RateLimiter) {
        let family = &mut self.limiters[endpoint as usize];
        family.merge(limiter);
        let sent = self.under_way[endpoint as usize].pop_front();
        if sent.is_some_and(|sent| !limiter.answered_since(sent)) {
            family.count_unanswered();
        }
        if let Some(until) = limiter.refused_until() {
            for other in &mut self.limiters {
                other.hold_until(until);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use http_client::http::{HeaderMap, HeaderValue};

    use super::*;

    /// A check's own search as `price_check` makes it: waited for, then spent; its fetch goes out
    /// at once.
    fn check(budget: &mut Budget) {
        assert_eq!(budget.hold(Endpoint::Search), Hold::Go);
        budget.spend(Endpoint::Search);
        assert_eq!(budget.hold(Endpoint::Fetch), Hold::Go);
        budget.spend(Endpoint::Fetch);
    }

    /// A response to a request to `endpoint`: a `429` refusing it for `state` seconds, or one
    /// showing `state` against the search policy captured live (2026-12-15, Path of Exile 2 1.0).
    fn learned(budget: &mut Budget, endpoint: Endpoint, status: u16, state: &'static str) {
        let mut headers = HeaderMap::new();
        if status == 429 {
            headers.insert("retry-after", HeaderValue::from_static(state));
        } else {
            headers.insert(
                "x-rate-limit-ip",
                HeaderValue::from_static("5:10:60,15:60:300,30:300:1800,600:21600:3600"),
            );
            headers.insert("x-rate-limit-ip-state", HeaderValue::from_static(state));
        }
        let mut limiter = budget.spend(endpoint);
        limiter.record_response(status, &headers);
        budget.learn(endpoint, &limiter);
    }

    #[test]
    fn nothing_learned_means_every_check_goes_out_at_once() {
        // The app holds nothing back on its own: a refusal is waited out when it comes, not
        // guessed in advance.
        let mut budget = Budget::default();
        for _ in 0..30 {
            check(&mut budget);
        }
    }

    #[test]
    fn a_published_window_is_waited_out() {
        // Four searches of five in ten seconds, three of them not the app's: the next one leaves
        // the fifth place to whoever makes them, and waits the window out.
        let mut budget = Budget::default();
        learned(
            &mut budget,
            Endpoint::Search,
            200,
            "4:10:0,4:60:0,4:300:0,4:21600:0",
        );
        let Hold::Wait(held) = budget.hold(Endpoint::Search) else {
            panic!("the search didn't wait for the ten-second window");
        };
        assert!((9..=10).contains(&held.wait.as_secs()), "{held:?}");
        assert!(!held.sign_in, "a signed-in player waits for it too");
        // A five-minute window one request from full is waited out too.
        let mut budget = Budget::default();
        learned(
            &mut budget,
            Endpoint::Search,
            200,
            "1:10:0,1:60:0,29:300:0,29:21600:0",
        );
        let Hold::Wait(held) = budget.hold(Endpoint::Search) else {
            panic!("the search didn't wait for the five-minute window");
        };
        assert!((299..=300).contains(&held.wait.as_secs()), "{held:?}");
        // Signed in, the player has twice the room in it: the search goes on.
        assert!(held.sign_in);
        budget.sign_in();
        assert_eq!(budget.hold(Endpoint::Search), Hold::Go);
        // Six hours' searches spent: the wait is too long to sit out, but not for want of a way on.
        learned(
            &mut budget,
            Endpoint::Search,
            200,
            "1:10:0,1:60:0,1:300:0,599:21600:0",
        );
        assert!(matches!(
            budget.hold(Endpoint::Search),
            Hold::Stop(RateLimitedFor {
                refused: false,
                sign_in: true,
                ..
            })
        ));
        budget.sign_in();
        assert_eq!(budget.hold(Endpoint::Search), Hold::Go);
    }

    #[test]
    fn a_search_under_way_takes_its_place_before_it_is_answered() {
        let mut budget = Budget::default();
        for state in ["1:10:0,1:60:0", "2:10:0,2:60:0", "3:10:0,3:60:0"] {
            learned(&mut budget, Endpoint::Search, 200, state);
        }
        let first = budget.spend(Endpoint::Search);
        assert_eq!(budget.hold(Endpoint::Search), Hold::Go);
        budget.spend(Endpoint::Search);
        // Five of five, two of them on their way.
        assert!(matches!(budget.hold(Endpoint::Search), Hold::Wait(_)));
        assert_eq!(budget.hold(Endpoint::Fetch), Hold::Go);
        // One never gets an answer: the site may have counted it all the same.
        budget.learn(Endpoint::Search, &first);
        assert!(matches!(budget.hold(Endpoint::Search), Hold::Wait(_)));
    }

    #[test]
    fn a_refusal_is_waited_out_and_holds_every_endpoint() {
        // A refusal without any window (`Retry-After: 600`): the request waits it out and is sent
        // again, and so does a request of another family -- the restriction is on the whole IP
        // (live 2026-09-23 a refused fetch was followed by a refused search).
        let mut budget = Budget::default();
        learned(&mut budget, Endpoint::Fetch, 429, "600");
        for endpoint in [Endpoint::Search, Endpoint::Fetch] {
            let Hold::Wait(held) = budget.hold(endpoint) else {
                panic!("a {endpoint:?} request didn't wait the refusal out");
            };
            assert!((599..=600).contains(&held.wait.as_secs()), "{held:?}");
            assert!(
                !held.sign_in,
                "a refusal is the address's, signed in or not"
            );
        }
        // A refusal of a few seconds is waited out too.
        let mut budget = Budget::default();
        learned(&mut budget, Endpoint::Search, 429, "5");
        assert!(matches!(
            budget.hold(Endpoint::Search),
            Hold::Wait(Held { .. })
        ));
    }

    #[test]
    fn a_wait_past_what_a_request_sits_out_says_when_to_try_again() {
        let mut budget = Budget::default();
        learned(&mut budget, Endpoint::Search, 429, "3600");
        assert!(matches!(
            budget.hold(Endpoint::Search),
            Hold::Stop(RateLimitedFor { refused: true, .. })
        ));
    }
}
