//! The prices of the skill gems a remnant of an Expedition gives, which the app shows beside the
//! rows of the game's book.
//!
//! The Currency Exchange doesn't trade cut skill gems and no price site lists them, so the trade
//! site's listings are all there is, and it allows a signed-out client few requests. The
//! maintainer's server therefore asks it once a day for every such gem, in place of each player's
//! app, and hands the answer over: `oracle-web gems set` keeps the document as it came in Redis,
//! under [`KEY`], for [`KEEP_SECS`] -- a server that stops gathering leaves the app without gem
//! prices rather than with ever older ones. The app asks for it at
//! [`oracle_protocol::GEM_PRICES_PATH`] ([`GemPrices`]). Nothing about it is counted.
//!
//! The document is read through a short cache ([`Gems`]), so a new one takes up to [`CACHE_SECS`]
//! to reach the apps.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use oracle_protocol::GemPrices;
use parking_lot::Mutex;

use crate::store::Store;
use crate::{App, moscow, releases};

/// Where the document is kept.
pub const KEY: &str = "oracle:gems";
/// How long `gems set` keeps a document, in seconds.
pub const KEEP_SECS: i64 = 14 * 86_400;
/// How long the document read from the store is used before it is read again, in seconds.
pub const CACHE_SECS: i64 = 60;
/// How soon a read that failed is tried again, in seconds; the document last read stands
/// meanwhile.
const RETRY_SECS: i64 = 5;
/// How far ahead of this clock a document may say it was gathered, in seconds: two machines'
/// clocks need not agree.
const AHEAD_SECS: i64 = 3600;

/// The document as this process last read it from the store.
#[derive(Default)]
pub struct Gems {
    cache: Mutex<Cache>,
    /// Held while the document is read: one request reads it, and the others that found it stale
    /// wait for that read instead of each making their own.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Cache {
    document: Option<Document>,
    /// Until when `document` is used (Unix seconds); 0 before the first read.
    valid_until: i64,
}

/// A document ready to send: its bytes and their ETag.
#[derive(Clone)]
struct Document {
    json: Bytes,
    etag: HeaderValue,
}

impl Gems {
    /// The answer of `GET /api/v1/gem-prices` at `now`: the document, `304` when `headers` name
    /// its ETag, and 503 while there is none.
    async fn answer(&self, store: &Store, headers: &HeaderMap, now: i64) -> Response {
        match self.document(store, now).await {
            Some(document) => releases::revalidated(&document.json, &document.etag, headers),
            None => (StatusCode::SERVICE_UNAVAILABLE, "no gem prices yet").into_response(),
        }
    }

    /// The document at `now`, from the store at most every [`CACHE_SECS`]; while the store can't
    /// be read, the last one read stands.
    async fn document(&self, store: &Store, now: i64) -> Option<Document> {
        if let Some(known) = self.cached(now) {
            return known;
        }
        let _reading = self.reading.lock().await;
        // The request that held the read before this one may have brought the document in.
        if let Some(known) = self.cached(now) {
            return known;
        }
        let read = store.text(KEY, now).await;
        let mut cache = self.cache.lock();
        match read {
            Some(text) => {
                cache.document = text.map(|text| {
                    let etag = releases::strong_etag(text.as_bytes());
                    Document {
                        json: Bytes::from(text),
                        etag,
                    }
                });
                cache.valid_until = now + CACHE_SECS;
            }
            None => cache.valid_until = now + RETRY_SECS,
        }
        cache.document.clone()
    }

    /// The document, or that there is none, when what was read is still good at `now`.
    fn cached(&self, now: i64) -> Option<Option<Document>> {
        let cache = self.cache.lock();
        (now < cache.valid_until).then(|| cache.document.clone())
    }
}

/// `GET /api/v1/gem-prices`: see [`Gems::answer`].
pub async fn prices(State(app): State<Arc<App>>, request: Request) -> Response {
    app.gems
        .answer(&app.store, request.headers(), moscow::now())
        .await
}

/// Whether `json` is a document the app can use at `now`: a [`GemPrices`] with at least one price,
/// every price a positive number, gathered no more than [`AHEAD_SECS`] ahead of `now`. One without
/// a single price would only replace a good one. What it holds in one line, or what is wrong with
/// it.
pub fn check(json: &str, now: i64) -> Result<String, String> {
    let prices: GemPrices = serde_json::from_str(json)
        .map_err(|problem| format!("not a gem prices document: {problem}"))?;
    if !i64::try_from(prices.gathered).is_ok_and(|gathered| gathered <= now + AHEAD_SECS) {
        return Err(format!("gathered in the future, at {}", prices.gathered));
    }
    let mut leagues = Vec::with_capacity(prices.leagues.len());
    let mut any_priced = false;
    for (league, gems) in &prices.leagues {
        let mut priced = 0;
        for gem in gems {
            let Some(price) = &gem.price else {
                continue;
            };
            if !(price.amount.is_finite() && price.amount > 0.0) {
                return Err(format!(
                    "{league}: the price of {} (level {}) is not a positive number",
                    gem.name, gem.level
                ));
            }
            priced += 1;
        }
        any_priced |= priced > 0;
        leagues.push(format!("{league}: {} gems, {priced} priced", gems.len()));
    }
    if !any_priced {
        return Err("not a single gem has a price".to_owned());
    }
    Ok(leagues.join("; "))
}

/// `gems set`: makes `json`, a document [`check`] took, the one the service hands out, for
/// [`KEEP_SECS`]. Whether the store took it.
pub async fn set(store: &Store, json: &str, now: i64) -> bool {
    store.set_text(KEY, json, now + KEEP_SECS, now).await
}

#[cfg(test)]
mod tests {
    use axum::http::header;
    use http_body_util::BodyExt as _;

    use super::*;

    /// 2026-09-26 12:00 in Moscow.
    const NOON: i64 = 1_790_413_200;

    /// A document as the maintainer's server hands it over: one gem with a price, one nobody
    /// sells.
    fn document(gathered: i64, amount: f64) -> String {
        format!(
            r#"{{"gathered":{gathered},"leagues":{{"Conquerors of Wraeclast":[{{"name":"Skyfall","level":20,"listed":2575,"price":{{"amount":{amount},"currency":"exalted"}}}},{{"name":"Leylines","level":0,"listed":0,"price":null}}]}}}}"#
        )
    }

    /// The status, the ETag and the body of an answer at `now` to a request that has `etag`, if
    /// one is given.
    async fn ask(
        gems: &Gems,
        store: &Store,
        etag: Option<&HeaderValue>,
        now: i64,
    ) -> (StatusCode, Option<HeaderValue>, Bytes) {
        let mut headers = HeaderMap::new();
        if let Some(etag) = etag {
            headers.insert(header::IF_NONE_MATCH, etag.clone());
        }
        let response = gems.answer(store, &headers, now).await;
        let status = response.status();
        let etag = response.headers().get(header::ETAG).cloned();
        if status == StatusCode::OK {
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
        }
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, etag, body)
    }

    #[tokio::test]
    async fn a_document_set_is_handed_out_and_revalidated_until_it_expires() {
        let (store, gems) = (Store::memory(), Gems::default());
        let (status, etag, _) = ask(&gems, &store, None, NOON).await;
        assert_eq!((status, etag), (StatusCode::SERVICE_UNAVAILABLE, None));

        let first = document(NOON, 40.0);
        check(&first, NOON).unwrap();
        assert!(set(&store, &first, NOON).await);
        // That there was none is remembered for a minute.
        let soon = NOON + CACHE_SECS - 1;
        assert_eq!(
            ask(&gems, &store, None, soon).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let read = NOON + CACHE_SECS;
        let (status, etag, body) = ask(&gems, &store, None, read).await;
        assert_eq!((status, &body[..]), (StatusCode::OK, first.as_bytes()));
        let etag = etag.unwrap();
        let (status, again, body) = ask(&gems, &store, Some(&etag), read).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert_eq!((again.as_ref(), body.len()), (Some(&etag), 0));

        // The next day's document replaces it, and the old ETag no longer names it.
        let second = document(NOON + 86_400, 41.0);
        assert!(set(&store, &second, NOON + 86_400).await);
        let (status, new, body) = ask(&gems, &store, Some(&etag), NOON + 86_400).await;
        assert_eq!((status, &body[..]), (StatusCode::OK, second.as_bytes()));
        assert_ne!(new.unwrap(), etag);

        // A server that stopped handing them over leaves none.
        let gone = NOON + 86_400 + KEEP_SECS;
        assert_eq!(
            ask(&gems, &store, None, gone).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn the_last_document_stands_while_redis_fails() {
        let store = Store::memory();
        // Nothing listens on port 1.
        let down = Store::redis("redis://127.0.0.1:1").unwrap();
        let gems = Gems::default();
        let json = document(NOON, 40.0);
        assert!(set(&store, &json, NOON).await);
        let (_, etag, _) = ask(&gems, &store, None, NOON).await;

        let stale = NOON + CACHE_SECS;
        let (status, same, body) = ask(&gems, &down, None, stale).await;
        assert_eq!((status, &body[..]), (StatusCode::OK, json.as_bytes()));
        assert_eq!(same, etag);
        // A process that never read one has none to stand by.
        assert_eq!(
            ask(&Gems::default(), &down, None, stale).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[test]
    fn a_document_the_app_could_not_use_is_refused() {
        for bad in [
            "",
            "not JSON",
            "{}",
            r#"{"gathered":1790413200,"leagues":{}}"#,
            r#"{"gathered":1790413200,"leagues":{"Conquerors of Wraeclast":[]}}"#,
            r#"{"gathered":1790413200,"leagues":{"Conquerors of Wraeclast":[{"name":"Leylines","level":0,"listed":0,"price":null}]}}"#,
            &document(NOON, 0.0),
            &document(NOON, -2.0),
            &document(NOON, 40.0).replace("40", "1e999"),
            &document(NOON + AHEAD_SECS + 1, 40.0),
        ] {
            assert!(check(bad, NOON).is_err(), "{bad}");
        }
        // The server's clock may be ahead.
        check(&document(NOON + AHEAD_SECS, 40.0), NOON).unwrap();
    }
}
