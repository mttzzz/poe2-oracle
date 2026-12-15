//! How a price check spends the trade API's request limits: one `RateLimiter` per endpoint family
//! the site limits on its own (`Endpoint`), the site's unpublished limit on searches and fetches
//! together (`Pace`), and what the next request does about the wait they ask for -- go, sit it
//! out, or stop (`Budget::hold`). `price_check` sends the requests, waits and tells the player
//! why; the rules are here, plain data, so that their tests run on every target.

use std::time::{Duration, Instant};

use trade_client::rate_limit::{Pace, RateLimiter};

/// Up to 10 listings per `fetch` request -- the trade API's own per-request limit -- and one
/// request per search. EE2 fetches a second page (listings 10-20, `trade-api.ts`), but two
/// fetches a check made fetches the tighter budget (50 per 5 minutes is 25 checks, against 30
/// searches), shared with the player's browser on the same IP: a refused fetch locked the owner
/// out for ten minutes on 2026-09-23. The ten cheapest listings already show the price. A check
/// spends more than that one search and one fetch only on the one more search a page asks for
/// when it gives reason to think cheaper listings in exalted or divine lie beyond it
/// (`price_check::fetch_listings`), and that one never waits for the limits and leaves the next
/// checks their room in the pace (`Patience::Never`).
pub const FETCH_PAGE_SIZE: usize = 10;
pub const FETCH_PAGES: usize = 1;

/// Longest wait a request sits out once the trade site has refused one (a `429`): the site
/// restricts the whole IP then, often for minutes (a live refusal carried `Retry-After: 259`), and
/// the search says so and when to try again instead of hanging that long.
pub const MAX_REFUSAL_WAIT: Duration = Duration::from_secs(15);

/// Longest wait a check's request sits out while the app holds it back -- for its own pace, or for
/// a published window one request from full -- counting down in the panel and searching by
/// itself after: a check's search and fetch refill in 67 s from an empty pace, and a one-minute
/// window's wait is its period. A longer one (a five-minute window's) stops the search with when
/// to try again. Player report #25 (2026-12-15): such a check stopped after 15 s and asked to be
/// tried again, so a player checking items one after another kept hitting the limit.
pub const MAX_HOLD_WAIT: Duration = Duration::from_secs(70);

/// The trade API's endpoint families, each under a rate-limit policy of its own: one
/// `RateLimiter` each, indexing `Budget::limiters`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Search,
    Fetch,
    /// The trade site's own buttons on a listing (`trade_client::whisper`).
    Whisper,
}

impl Endpoint {
    /// How much of the unpublished pace a request to this family takes as it goes out. A search
    /// takes its fetches' share too: once it has gone out, its listings are fetched without
    /// waiting on the pace, and no other check can take their room in between and leave the
    /// search spent for nothing. A fetch is paid for by its search; the listing buttons aren't
    /// under the pace.
    fn paced(self) -> u32 {
        match self {
            Endpoint::Search => 1 + FETCH_PAGES as u32,
            Endpoint::Fetch | Endpoint::Whisper => 0,
        }
    }
}

/// What a request does when the limits ask it to wait (`Budget::hold`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patience {
    /// Sits the wait out, saying so in the panel: a request the check can't do without.
    Wait,
    /// Doesn't wait at all: the request is the check's extra -- the one more search -- and is
    /// skipped instead, so that the listings the check has are never held back for it. It leaves
    /// the next checks their room in the pace, too (`Patience::spare`).
    Never,
}

impl Patience {
    /// How much of the pace must still be in hand after the request: none for a check's own; for
    /// the one more search, five more checks' search and fetch. The extra listings yield to the
    /// checks a player makes one after another, which would otherwise wait in their place.
    fn spare(self) -> u32 {
        match self {
            Patience::Wait => 0,
            Patience::Never => 5 * Endpoint::Search.paced(),
        }
    }
}

/// A request the app stops before sending (`Hold::Stop`): the wait the limits ask for outlasts
/// what a request of its patience sits out -- for one that never waits, any wait at all.
/// `refused`: the site itself restricted the IP (a `429`, on any endpoint); otherwise the app
/// holds back. Player report #18 (2026-10-20): the app said the site had limited searches when
/// only it had paused them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitedFor {
    pub wait: Duration,
    pub refused: bool,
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

/// A wait a request sits out (`Hold::Wait`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub wait: Duration,
    /// The app's own pace asks for it, not a published window or a refusal: the panel says that
    /// PoE2 Oracle spaces its searches out, not that the site limited them.
    pub paced: bool,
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
    /// The trade site's unpublished limit on searches and fetches together.
    pace: Pace,
}

impl Budget {
    /// What the next request to `endpoint` does: go now; wait as long as the published limits of
    /// its family (its limiter) and the unpublished pace ask -- a search until its fetch's share
    /// is in hand too, the one more search until it leaves the next checks their room
    /// (`Patience::spare`), while a request the pace doesn't count asks nothing of it; or stop,
    /// when that wait is longer than a request of this `patience` sits out (`MAX_HOLD_WAIT`, and
    /// `MAX_REFUSAL_WAIT` once the site has refused a request).
    pub fn hold(&self, endpoint: Endpoint, patience: Patience) -> Hold {
        let published = self.limiters[endpoint as usize].required_wait();
        let paced = match endpoint.paced() {
            0 => None,
            share => self.pace.wait_for_sparing(share, patience.spare()),
        };
        let Some(wait) = published.max(paced) else {
            return Hold::Go;
        };
        let now = Instant::now();
        let refused = self
            .limiters
            .iter()
            .any(|limiter| limiter.refused_until().is_some_and(|until| until > now));
        let longest = if refused {
            MAX_REFUSAL_WAIT
        } else {
            MAX_HOLD_WAIT
        };
        if patience == Patience::Never || wait > longest {
            return Hold::Stop(RateLimitedFor { wait, refused });
        }
        Hold::Wait(Held {
            wait,
            paced: !refused && paced == Some(wait),
        })
    }

    /// A request to `endpoint` goes out now: its share of the pace is taken, and it gets a copy of
    /// its family's limiter, which the network call teaches the response's limits outside any
    /// borrow of the app and `learn` merges back.
    pub fn spend(&mut self, endpoint: Endpoint) -> RateLimiter {
        self.pace.take(endpoint.paced());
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
        self.limiters[endpoint as usize].merge(limiter);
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

    /// A check's own search as `price_check` makes it: waited for, then spent; its fetch, paid for
    /// by the search, goes out at once.
    fn check(budget: &mut Budget) {
        assert_eq!(budget.hold(Endpoint::Search, Patience::Wait), Hold::Go);
        budget.spend(Endpoint::Search);
        assert_eq!(budget.hold(Endpoint::Fetch, Patience::Wait), Hold::Go);
        budget.spend(Endpoint::Fetch);
    }

    /// The one more search of a check, where the budget lets it go at once. Whether it went.
    fn one_more_search(budget: &mut Budget) -> bool {
        let goes = budget.hold(Endpoint::Fetch, Patience::Never) == Hold::Go
            && budget.hold(Endpoint::Search, Patience::Never) == Hold::Go;
        if goes {
            budget.spend(Endpoint::Search);
            budget.spend(Endpoint::Fetch);
        }
        goes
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
    fn a_check_held_back_by_the_pace_waits_for_it_instead_of_stopping() {
        // Player report #25 (2026-12-15), "I keep hitting API limits constantly": after the
        // checks the pace lets through at once, the next one stopped and asked to be tried again
        // in about a minute. It waits that minute now, counting down, and then searches.
        let mut budget = Budget::default();
        for _ in 0..10 {
            check(&mut budget);
        }
        let Hold::Wait(held) = budget.hold(Endpoint::Search, Patience::Wait) else {
            panic!("the eleventh check stopped instead of waiting");
        };
        assert!(held.paced, "{held:?}");
        assert!((60..=67).contains(&held.wait.as_secs()), "{held:?}");
    }

    #[test]
    fn a_search_that_went_out_has_its_listings_fetched_without_waiting() {
        // Two checks a moment apart with room for one: the first search takes its fetch's room
        // with it, so the second check waits before its search instead of the first one's fetch
        // being held back after its search was spent.
        let mut budget = Budget::default();
        for _ in 0..9 {
            check(&mut budget);
        }
        assert_eq!(budget.hold(Endpoint::Search, Patience::Wait), Hold::Go);
        budget.spend(Endpoint::Search);
        assert!(matches!(
            budget.hold(Endpoint::Search, Patience::Wait),
            Hold::Wait(Held { paced: true, .. })
        ));
        assert_eq!(budget.hold(Endpoint::Fetch, Patience::Wait), Hold::Go);
    }

    #[test]
    fn the_one_more_search_leaves_checks_in_a_row_their_room() {
        // From a full pace, checks one after another: the one more search goes with the first two
        // and then yields, and eight checks go out at once before one has to wait.
        let mut budget = Budget::default();
        let mut extras = 0;
        for made in 1..=8 {
            check(&mut budget);
            if one_more_search(&mut budget) {
                assert!(made <= 2, "the one more search of check {made} went out");
                extras += 1;
            }
        }
        assert_eq!(extras, 2);
        assert!(matches!(
            budget.hold(Endpoint::Search, Patience::Wait),
            Hold::Wait(_)
        ));
    }

    #[test]
    fn a_published_window_one_request_from_full_is_waited_out() {
        // Four searches of five in ten seconds: the next one waits the window out, the one more
        // search doesn't wait at all.
        let mut budget = Budget::default();
        learned(
            &mut budget,
            Endpoint::Search,
            200,
            "4:10:0,4:60:0,4:300:0,4:21600:0",
        );
        let Hold::Wait(held) = budget.hold(Endpoint::Search, Patience::Wait) else {
            panic!("the search didn't wait for the ten-second window");
        };
        assert!(!held.paced, "{held:?}");
        assert!((9..=10).contains(&held.wait.as_secs()), "{held:?}");
        assert!(matches!(
            budget.hold(Endpoint::Search, Patience::Never),
            Hold::Stop(RateLimitedFor { refused: false, .. })
        ));
        // A five-minute window one request from full is past what a check waits for.
        learned(
            &mut budget,
            Endpoint::Search,
            200,
            "1:10:0,1:60:0,29:300:0,29:21600:0",
        );
        assert!(matches!(
            budget.hold(Endpoint::Search, Patience::Wait),
            Hold::Stop(RateLimitedFor { refused: false, .. })
        ));
    }

    #[test]
    fn a_refusal_stops_every_request_but_a_short_one() {
        // The site refused a fetch for 259 s: searches stop too, saying the site restricted them.
        let mut budget = Budget::default();
        learned(&mut budget, Endpoint::Fetch, 429, "259");
        assert!(matches!(
            budget.hold(Endpoint::Search, Patience::Wait),
            Hold::Stop(RateLimitedFor { refused: true, .. })
        ));
        // A refusal of a few seconds is waited out, and isn't put down to the pace.
        let mut budget = Budget::default();
        learned(&mut budget, Endpoint::Search, 429, "5");
        assert!(matches!(
            budget.hold(Endpoint::Search, Patience::Wait),
            Hold::Wait(Held { paced: false, .. })
        ));
    }
}
