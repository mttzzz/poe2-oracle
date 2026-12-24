//! What the skill gems a remnant of an Expedition gives sell for (`rune_prices`). The Currency
//! Exchange doesn't trade them and poe2scout doesn't list them; the trade site does, but asking it
//! for each gem of an open book would spend the requests it allows the player's own price checks.
//! So the app's service has them, gathered once a day for everyone (`oracle_protocol::GemPrices`):
//! one request for all of them, when an open book shows a gem.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use futures::AsyncReadExt as _;
use http_client::{AsyncBody, HttpClient, HttpRequestExt as _};
use oracle_protocol::{GEM_PRICES_PATH, GemPrice, GemPrices};
use trade_client::cache::load_or_fetch;

/// How long a copy is used before the service is asked again. It has new ones once a day.
const MAX_AGE: Duration = Duration::from_secs(6 * 60 * 60);
/// How long the service has to answer: the rows of the open book wait for it, or for the last copy.
const REQUEST_LIMIT: Duration = Duration::from_secs(4);
/// Prices gathered longer ago say nothing of today's.
const TOO_OLD: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The gems' prices in `league`, none if they weren't gathered there or too long ago. `cache_dir`
/// keeps the service's last answer, which stands in for one that fails.
pub async fn fetch(
    client: &Arc<dyn HttpClient>,
    league: &str,
    cache_dir: &Path,
) -> Result<Vec<GemPrice>> {
    let kept = cache_dir.join("gem-prices.json");
    let prices = load_or_fetch(&kept, MAX_AGE, download(client)).await?;
    Ok(of_league(prices, league, SystemTime::now()))
}

async fn download(client: &Arc<dyn HttpClient>) -> Result<GemPrices> {
    let url = oracle_protocol::url(GEM_PRICES_PATH);
    let what = || format!("GET {url}");
    let request = http_client::Request::get(&url)
        .timeout(REQUEST_LIMIT)
        .body(AsyncBody::default())
        .with_context(what)?;
    let mut response = client.send(request).await.with_context(what)?;
    let status = response.status();
    ensure!(status.is_success(), "{}: {status}", what());
    let mut body = String::new();
    response
        .body_mut()
        .read_to_string(&mut body)
        .await
        .with_context(what)?;
    serde_json::from_str(&body).context("parsing the gem prices")
}

fn of_league(mut prices: GemPrices, league: &str, now: SystemTime) -> Vec<GemPrice> {
    let gathered = UNIX_EPOCH + Duration::from_secs(prices.gathered);
    // An error is a clock set back: gathered just now, as far as it knows.
    let age = now.duration_since(gathered).unwrap_or_default();
    if age > TOO_OLD {
        return Vec::new();
    }
    prices.leagues.remove(league).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leagues_prices_count_for_a_week() {
        // As `oracle-web gems set` takes them.
        let prices: GemPrices = serde_json::from_str(
            r#"{"gathered":1798088400,"leagues":{
                "Conquerors of Wraeclast":[
                    {"name":"Skyfall","level":20,"listed":2575,
                     "price":{"amount":1.0,"currency":"regal"}},
                    {"name":"Leylines","level":0,"listed":0,"price":null}],
                "HC Conquerors of Wraeclast":[]}}"#,
        )
        .unwrap();
        let days = |days: u64| {
            UNIX_EPOCH + Duration::from_secs(1_798_088_400) + Duration::from_secs(days * 86_400)
        };
        let at = |league, now| of_league(prices.clone(), league, now);
        let league = "Conquerors of Wraeclast";
        assert_eq!(at(league, days(6)), prices.leagues[league]);
        assert_eq!(at(league, days(8)), []);
        assert_eq!(at("Standard", days(0)), []);
        // A PC whose clock is behind.
        assert_eq!(at(league, UNIX_EPOCH), prices.leagues[league]);
    }
}
