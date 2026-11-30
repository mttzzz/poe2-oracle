//! The owner's own addresses, which no statistic counts.
//!
//! The owner's home address is left out of every count, the site's and the app's: with it in, his
//! own testing would be the busiest user there is. Which address that is can change at any time --
//! a home connection renews its address -- so the service doesn't take it from its configuration:
//! the hive host, which sits behind the same address, tells it. `oracle-web owner set <key>...`
//! replaces the Redis set `oracle:owner:ips` with the keys it is given; the set expires after
//! [`KEEP_SECS`], so the hive has to keep telling, and a hive that stops leaves the owner counted
//! again rather than some stranger's address excluded for good. A client asks what key the service
//! has for it at [`IP_PATH`], which is how the hive learns the address to tell.
//!
//! A key is what [`limits::client_key`] gives: an IPv4 address, or an IPv6 address's /64.
//!
//! Requests from these keys count nothing anywhere but one `owner_request`
//! ([`crate::stats::Stat::OwnerRequest`]) for each that would have counted something. The set is read
//! through a short cache ([`Owners`]), so a change takes up to [`CACHE_SECS`] to reach the requests.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};

use axum::extract::{ConnectInfo, Request};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use parking_lot::Mutex;

use crate::limits;
use crate::store::Store;

/// Where the owner's keys are kept.
pub const KEY: &str = "oracle:owner:ips";
/// How long `owner set` keeps its keys, in seconds.
pub const KEEP_SECS: i64 = 7 * 86_400;
/// Where a client asks which key the service has for it.
pub const IP_PATH: &str = "/api/v1/ip";
/// How long the set read from the store is used before it is read again, in seconds: the longest
/// a change takes to reach a request.
pub const CACHE_SECS: i64 = 60;
/// How soon a read that failed is tried again, in seconds; the set last read stands meanwhile.
const RETRY_SECS: i64 = 5;

/// The owner's keys as this process last read them from the store.
#[derive(Default)]
pub struct Owners {
    cache: Mutex<Cache>,
    /// Held while the set is read: one request reads it, and the others that found it stale wait
    /// for that read instead of each making their own.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Cache {
    keys: HashSet<String>,
    /// Until when `keys` is used (Unix seconds); 0 before the first read.
    valid_until: i64,
}

impl Owners {
    /// Whether `client`, a [`limits::client_key`], is one of the owner's keys at `now`. The set
    /// comes from the store at most every [`CACHE_SECS`]; while the store can't be read, the
    /// last set read stands, and nobody is the owner before the first.
    pub async fn contains(&self, store: &Store, client: &str, now: i64) -> bool {
        if let Some(known) = self.cached(client, now) {
            return known;
        }
        let _reading = self.reading.lock().await;
        // The request that held the read before this one may have brought the set in.
        if let Some(known) = self.cached(client, now) {
            return known;
        }
        let read = store.members(KEY, now).await;
        let mut cache = self.cache.lock();
        match read {
            Some(keys) => {
                cache.keys = keys;
                cache.valid_until = now + CACHE_SECS;
            }
            None => cache.valid_until = now + RETRY_SECS,
        }
        cache.keys.contains(client)
    }

    /// Whether `client` is a key, when the set read is still good at `now`.
    fn cached(&self, client: &str, now: i64) -> Option<bool> {
        let cache = self.cache.lock();
        (now < cache.valid_until).then(|| cache.keys.contains(client))
    }
}

/// `GET /api/v1/ip`: the key the service has for the client, as plain text -- what `owner set`
/// takes. It counts nothing, not even as the owner's.
pub async fn ip(request: Request) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip());
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        limits::client_key(request.headers(), peer),
    )
        .into_response()
}

/// The key an argument of `owner set` stands for: an address -- IPv4, or IPv6 of which the key is
/// the /64 -- or a key as `/api/v1/ip` says it (`2001:db8:1:2::/64`). `None` for anything else, so
/// a typo is stopped at the command and never becomes a key that matches nobody.
pub fn key_of(argument: &str) -> Option<String> {
    let argument = argument.trim();
    if let Some(prefix) = argument.strip_suffix("/64") {
        let address: Ipv6Addr = prefix.parse().ok()?;
        // A /64 names its prefix alone: with host bits it is another thing.
        return address.segments()[4..]
            .iter()
            .all(|&segment| segment == 0)
            .then(|| limits::key_of(IpAddr::V6(address)));
    }
    argument.parse().ok().map(limits::key_of)
}

/// `owner set`: makes `keys` the owner's, whatever the set held before, for [`KEEP_SECS`].
/// Whether the store took them.
pub async fn set(store: &Store, keys: &[String], now: i64) -> bool {
    store.replace_members(KEY, keys, now + KEEP_SECS, now).await
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::HeaderValue;
    use http_body_util::BodyExt as _;

    use super::*;

    /// 2026-09-26 12:00 in Moscow.
    const NOON: i64 = 1_790_413_200;

    fn keys(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn an_argument_is_an_address_or_the_key_the_service_says() {
        for (argument, key) in [
            ("203.0.113.9", Some("203.0.113.9")),
            (" 203.0.113.9\n", Some("203.0.113.9")),
            // An IPv6 address stands for its /64, as a client's address counts.
            ("2001:db8:1:2:aaaa::1", Some("2001:db8:1:2::/64")),
            ("2001:DB8:1:2::1", Some("2001:db8:1:2::/64")),
            // The key as `/api/v1/ip` answers it.
            ("2001:db8:1:2::/64", Some("2001:db8:1:2::/64")),
            ("::ffff:203.0.113.9", Some("203.0.113.9")),
            // What is no key.
            ("2001:db8:1:2::1/64", None),
            ("203.0.113.0/24", None),
            ("203.0.113.9/64", None),
            ("203.0.113", None),
            ("home", None),
            ("unknown", None),
            ("", None),
        ] {
            assert_eq!(key_of(argument).as_deref(), key, "{argument:?}");
        }
    }

    #[tokio::test]
    async fn the_set_comes_from_the_store_and_is_read_again_after_a_minute() {
        let (store, owners) = (Store::memory(), Owners::default());
        // Nobody is the owner before the set exists.
        assert!(!owners.contains(&store, "203.0.113.9", NOON).await);
        assert!(set(&store, &keys(&["203.0.113.9", "2001:db8:1:2::/64"]), NOON).await);
        // The empty set was read a moment ago: the new one waits for the minute to pass.
        assert!(
            !owners
                .contains(&store, "203.0.113.9", NOON + CACHE_SECS - 1)
                .await
        );
        assert!(
            owners
                .contains(&store, "203.0.113.9", NOON + CACHE_SECS)
                .await
        );
        assert!(
            owners
                .contains(&store, "2001:db8:1:2::/64", NOON + CACHE_SECS)
                .await
        );
        assert!(
            !owners
                .contains(&store, "203.0.113.10", NOON + CACHE_SECS)
                .await
        );

        // A new set replaces the old one, which the readers go on using for the minute.
        assert!(set(&store, &keys(&["203.0.113.10"]), NOON + CACHE_SECS + 1).await);
        let later = NOON + CACHE_SECS + 30;
        assert!(owners.contains(&store, "203.0.113.9", later).await);
        assert!(!owners.contains(&store, "203.0.113.10", later).await);
        let after = NOON + 2 * CACHE_SECS;
        assert!(!owners.contains(&store, "203.0.113.9", after).await);
        assert!(owners.contains(&store, "203.0.113.10", after).await);
    }

    #[tokio::test]
    async fn the_keys_are_kept_for_seven_days_and_then_nobody_is_the_owner() {
        let (store, owners) = (Store::memory(), Owners::default());
        assert!(set(&store, &keys(&["203.0.113.9"]), NOON).await);
        let last = NOON + KEEP_SECS - 1;
        assert!(owners.contains(&store, "203.0.113.9", last).await);
        let gone = NOON + KEEP_SECS;
        assert!(
            !owners
                .contains(&store, "203.0.113.9", gone + CACHE_SECS)
                .await
        );
        assert!(store.members(KEY, gone).await.unwrap().is_empty());
        // Refreshed before that, they stay.
        assert!(set(&store, &keys(&["203.0.113.9"]), NOON + KEEP_SECS - 100).await);
        assert!(
            owners
                .contains(&store, "203.0.113.9", NOON + KEEP_SECS + 2 * CACHE_SECS)
                .await
        );
    }

    #[tokio::test]
    async fn a_client_is_told_its_key() {
        for (forwarded, key) in [
            ("203.0.113.9", "203.0.113.9"),
            ("1.1.1.1, 203.0.113.9", "203.0.113.9"),
            ("2001:db8:1:2:aaaa::1", "2001:db8:1:2::/64"),
        ] {
            let mut request = Request::new(Body::empty());
            request
                .headers_mut()
                .insert("x-forwarded-for", HeaderValue::from_str(forwarded).unwrap());
            let response = ip(request).await;
            assert_eq!(
                response.headers()[header::CONTENT_TYPE],
                "text/plain; charset=utf-8"
            );
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(body, key.as_bytes(), "{forwarded}");
            // What it says is a key `owner set` takes as it is.
            assert_eq!(key_of(key).as_deref(), Some(key));
        }
    }
}
