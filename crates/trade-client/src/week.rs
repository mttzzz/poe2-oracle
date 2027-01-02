//! The week of the exchange items poe2scout has none of, from GGG's own record of the exchange
//! (`cx`): a league's new currency above all. poe2scout lists a category of items once somebody
//! adds it there, and had none of Path of Exile 2 1.0's Forgemarks three weeks after the release
//! (player report #32); 65 of the items the exchange traded on 2027-01-02 had no week there.
//!
//! A week is seven points and the price now. Each point is the hour from midnight UTC of one of the
//! last seven days at least half a day old, valued as the market itself is, so the oldest is six and
//! a half to seven and a half days back. One hour is enough: on 2027-01-02 it told the change of
//! the 14 Forgemarks traded all week as three hours did, and as poe.ninja, in the currency
//! poe.ninja counts each of them in. An item that fewer than [`LIQUID_MIN`] units changed hands
//! of in that hour has no price for the day: a few of a thin one go for anything.
//!
//! An hour of the record holds every league's trades, 4 MB of JSON, and is a quarter of a megabyte
//! on the wire (`cx::download_hour`). So the days are downloaded only when a check meets an item
//! that needs them ([`cx::Market::week_wanted`]), one after another by [`AT_ONCE`], and kept as what
//! each item cost: `cx-week-{league}.json` in the cache folder. From then on it's one hour a day.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use futures::StreamExt;
use futures::stream;
use http_client::HttpClient;
use serde::{Deserialize, Serialize};

use crate::cache::{league_file_name, read_stale_cache, write_cache};
use crate::cx::{self, DIVINE, EXALTED, HOUR, LIQUID_MIN};

const DAY: u64 = 24 * HOUR;
/// How many days' points a week has beside the price now.
const DAYS: u64 = 7;
/// How many hours of the record download at once: each is 4 MB of JSON while it's read.
const AT_ONCE: usize = 2;

/// The last seven days of one league's exchange, oldest first, as far as they are known.
#[derive(Debug, Clone, PartialEq)]
pub struct Week(Vec<Option<Day>>);

/// What a league's exchange items cost on one day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Day {
    /// The hour the prices are from, in unix time.
    start: u64,
    /// In Exalted Orbs, by trade id.
    prices: HashMap<String, f64>,
}

impl Week {
    /// The days of `league`'s week at `now` that `cache_dir` keeps.
    pub(crate) fn kept(league: &str, cache_dir: &Path, now: u64) -> Week {
        let mut kept: Vec<Day> =
            read_stale_cache(&week_path(league, cache_dir)).unwrap_or_default();
        Week(
            days(now)
                .map(|start| {
                    let at = kept.iter().position(|day| day.start == start)?;
                    Some(kept.swap_remove(at))
                })
                .collect(),
        )
    }

    /// Whether every day of it is known.
    pub(crate) fn is_whole(&self) -> bool {
        self.0.iter().all(Option::is_some)
    }

    /// `trade_id`'s price on each day, in Exalted Orbs; `None` for a day without one.
    pub(crate) fn of(&self, trade_id: &str) -> impl Iterator<Item = Option<f64>> {
        self.0
            .iter()
            .map(move |day| day.as_ref()?.prices.get(trade_id).copied())
    }
}

/// `league`'s week now, its days downloaded where `cache_dir` doesn't keep them yet. One that
/// fails to download is logged and left out.
pub async fn fetch_week(client: &Arc<dyn HttpClient>, league: &str, cache_dir: &Path) -> Week {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    fetch_week_at(client, league, cache_dir, now).await
}

pub(crate) async fn fetch_week_at(
    client: &Arc<dyn HttpClient>,
    league: &str,
    cache_dir: &Path,
    now: u64,
) -> Week {
    let Week(mut known) = Week::kept(league, cache_dir, now);
    let missing: Vec<(usize, u64)> = days(now)
        .enumerate()
        .filter(|&(at, _)| known[at].is_none())
        .collect();
    let downloads: Vec<(usize, Result<Day>)> = stream::iter(missing)
        .map(|(at, start)| async move { (at, download_day(client, league, start).await) })
        .buffer_unordered(AT_ONCE)
        .collect()
        .await;
    let mut news = false;
    for (at, download) in downloads {
        match download {
            Ok(day) => {
                known[at] = Some(day);
                news = true;
            }
            Err(err) => log::warn!("leaving a day out of the exchange's week: {err:#}"),
        }
    }
    if news {
        let path = week_path(league, cache_dir);
        let kept: Vec<&Day> = known.iter().flatten().collect();
        if let Err(err) = write_cache(&path, &kept) {
            log::warn!("keeping {}: {err:#}", path.display());
        }
    }
    Week(known)
}

/// The hours a week at `now` is told by, oldest first (see the module doc).
fn days(now: u64) -> impl Iterator<Item = u64> {
    let newest = now.saturating_sub(DAY / 2) / DAY * DAY;
    (0..DAYS).map(move |day| newest.saturating_sub((DAYS - 1 - day) * DAY))
}

/// The hour from `start` of GGG's record as `league`'s prices. A day without a price -- the league
/// hadn't begun, or the record has no such hour -- is a day all the same, and not asked for again.
async fn download_day(client: &Arc<dyn HttpClient>, league: &str, start: u64) -> Result<Day> {
    let market = cx::download_hour(client, start)
        .await?
        .and_then(|hour| cx::build_market(league, &[(start, Arc::new(hour))]).ok());
    let prices = market.map_or_else(HashMap::new, |market| {
        market
            .prices()
            .filter(|price| price.units >= LIQUID_MIN)
            .map(|price| {
                let exalted = price.divine_value * market.exalted_per_divine;
                (price.id.clone(), exalted)
            })
            .collect()
    });
    Ok(Day { start, prices })
}

fn week_path(league: &str, cache_dir: &Path) -> PathBuf {
    cache_dir.join(league_file_name("cx-week", league))
}

/// A week's change in percent and its points as the market card draws them: each of `days`' prices
/// of `trade_id` (in Exalted Orbs, oldest first) in percent against the first. `None` and no points
/// without two days of prices. The Exalted Orb's own week -- flat at one -- is the Divine Orb's
/// turned over: its worth in divines.
pub(crate) fn change(
    trade_id: &str,
    days: impl FnOnce(&str) -> Vec<Option<f64>>,
) -> (Option<f64>, Vec<Option<f64>>) {
    let days = if trade_id == EXALTED {
        let divines = days(DIVINE).into_iter();
        divines.map(|day| day.map(|price| 1.0 / price)).collect()
    } else {
        days(trade_id)
    };
    let mut priced = days.iter().flatten();
    let (Some(&first), Some(_)) = (priced.next(), priced.next()) else {
        return (None, Vec::new());
    };
    let points: Vec<Option<f64>> = days
        .iter()
        .map(|day| day.map(|price| (price / first - 1.0) * 100.0))
        .collect();
    (points.iter().flatten().last().copied(), points)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use futures::executor::block_on;
    use futures::future::BoxFuture;
    use http_client::http::HeaderValue;
    use http_client::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING};
    use http_client::{AsyncBody, Request, Response, Url};

    use crate::cx::{Market, fetch_market_at};

    use super::*;

    /// GGG's record of the hour from midnight UTC of 2026-12-26 to 2027-01-02, cut down to
    /// Conquerors of Wraeclast's markets among the core currencies and of Sanguine Iron, Incurable
    /// Hide and Darktongue's Reproach with them, by the hour's start.
    const HOURS: &str = include_str!("../tests/fixtures/cx-week-20270102.json");
    const LEAGUE: &str = "Conquerors of Wraeclast";
    const JAN_2: u64 = 1_798_848_000;
    /// 01:04 UTC: the hour from midnight is out, the next under way.
    const NOW: u64 = JAN_2 + HOUR + 240;

    /// poe2scout without the league's Forgemarks: its one category has the Divine Orb.
    const SCOUT_CATEGORIES: &str = r#"{"CurrencyCategories":[{"ApiId":"currency"}]}"#;
    const SCOUT_CURRENCY: &str = r#"{"CurrentPage":1,"Pages":1,"Total":1,"Items":[{"ItemId":291,"ApiId":"divine","Text":"Divine Orb","CurrentPrice":366.8,"PriceLogs":[null,{"Price":358.3},{"Price":382.2}]}]}"#;

    /// GGG's CDN with [`HOURS`], each gzipped for who asks for that, and poe2scout as above. `asked`
    /// notes the hours the CDN was asked for and had; with `cdn_down` it has none to give.
    #[derive(Default)]
    struct Sites {
        asked: Mutex<Vec<u64>>,
        cdn_down: bool,
    }

    impl HttpClient for Sites {
        fn user_agent(&self) -> Option<&HeaderValue> {
            None
        }

        fn proxy(&self) -> Option<&Url> {
            None
        }

        fn send(
            &self,
            request: Request<AsyncBody>,
        ) -> BoxFuture<'static, Result<Response<AsyncBody>>> {
            let uri = request.uri();
            let hour = uri.path().strip_prefix("/api/currency-exchange/poe2/");
            let answer = if let Some(hour) = hour {
                let hours: HashMap<String, serde_json::Value> =
                    serde_json::from_str(HOURS).expect("the fixture parses");
                match hours.get(hour) {
                    _ if self.cdn_down => Response::builder().status(503).body("".into()),
                    None => Response::builder().status(404).body("".into()),
                    Some(served) => {
                        self.asked.lock().unwrap().push(hour.parse().unwrap());
                        let gzip = Some(&HeaderValue::from_static("gzip"));
                        assert_eq!(request.headers().get(ACCEPT_ENCODING), gzip);
                        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
                        packed.write_all(served.to_string().as_bytes()).unwrap();
                        Response::builder()
                            .header(CONTENT_ENCODING, "gzip")
                            .body(packed.finish().unwrap().into())
                    }
                }
            } else {
                let body = match uri.path().rsplit('/').next() {
                    Some("Categories") => SCOUT_CATEGORIES,
                    Some("ByCategory") => SCOUT_CURRENCY,
                    _ => "[]",
                };
                Response::builder().body(body.into())
            };
            Box::pin(async move { answer.map_err(anyhow::Error::from) })
        }
    }

    /// A fresh cache folder under the system temp dir, removed on drop.
    struct ScratchDir(PathBuf);

    impl ScratchDir {
        fn new() -> ScratchDir {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let name = format!("poe2-oracle-week-test-{}-{n}", std::process::id());
            ScratchDir(std::env::temp_dir().join(name))
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The market at `now`, and how many of the week's days it then took to download.
    fn market_and_week(
        sites: &Arc<Sites>,
        cache_dir: &ScratchDir,
        now: u64,
    ) -> (Market, Market, usize) {
        let client: Arc<dyn HttpClient> = sites.clone();
        let market = block_on(fetch_market_at(&client, LEAGUE, &cache_dir.0, now))
            .expect("the market loads");
        sites.asked.lock().unwrap().clear();
        let week = block_on(fetch_week_at(&client, LEAGUE, &cache_dir.0, now));
        let mut filled = market.clone();
        filled.add_week(&week);
        let asked = sites.asked.lock().unwrap().len();
        (market, filled, asked)
    }

    fn rounded(change: Option<f64>) -> Option<f64> {
        change.map(|change| (change * 100.0).round() / 100.0)
    }

    #[test]
    fn a_reported_forgemark_s_week_is_told_by_the_exchange_s_own_record() {
        // Report #32, 2027-01-02 (1.1.10, EN client): "conqueror currency doesnt show 7day %
        // change like poeninja does!"
        let (sites, cache_dir) = (Arc::new(Sites::default()), ScratchDir::new());
        let (bare, filled, asked) = market_and_week(&sites, &cache_dir, NOW);

        assert_eq!(bare.price("sanguine-iron").unwrap().change_7d, None);
        assert!(bare.week_wanted("sanguine-iron"));
        assert_eq!(asked, 7);
        // 281.66 exalted on 12-26, 332.36 now.
        let iron = filled.price("sanguine-iron").unwrap();
        assert_eq!(rounded(iron.change_7d), Some(18.0));
        assert_eq!((iron.sparkline.len(), iron.sparkline[0]), (8, Some(0.0)));
        let hide = filled.price("incurable-hide").unwrap();
        assert_eq!(rounded(hide.change_7d), Some(-14.24));
        // 9 to 17 of this gem an hour, for 5.5 exalted one day and 29.9 another: no week in that.
        let gem = filled.price("darktongues-reproach").unwrap();
        assert_eq!((gem.change_7d, gem.sparkline.len()), (None, 0));
        assert!(!filled.week_wanted("darktongues-reproach"));
        // poe2scout has the Divine Orb's week, and the Exalted Orb's from it.
        assert!(!bare.week_wanted("divine") && !bare.week_wanted("exalted"));
        for market in [&bare, &filled] {
            let divine = market.price("divine").unwrap();
            assert_eq!(rounded(divine.change_7d), Some(-6.25));
        }
    }

    #[test]
    fn a_week_is_kept_and_then_takes_one_hour_a_day() {
        let (sites, cache_dir) = (Arc::new(Sites::default()), ScratchDir::new());
        let (_, filled, _) = market_and_week(&sites, &cache_dir, NOW);
        // An hour later the market has it from the start.
        let (kept, _, asked) = market_and_week(&sites, &cache_dir, NOW + HOUR);
        let change = |market: &Market| market.price("sanguine-iron").unwrap().change_7d;
        assert_eq!((change(&kept), asked), (change(&filled), 0));
        assert!(!kept.week_wanted("sanguine-iron"));
        // At noon 01-02 becomes its newest day and 12-26 leaves: 284.68 exalted on 12-27.
        let (kept, filled, asked) = market_and_week(&sites, &cache_dir, JAN_2 + DAY / 2);
        assert!(kept.week_wanted("sanguine-iron"));
        assert_eq!(asked, 1);
        assert_eq!(rounded(change(&filled)), Some(16.75));
    }

    #[test]
    fn days_that_fail_to_download_are_asked_for_again() {
        let cache_dir = ScratchDir::new();
        let sites = Arc::new(Sites::default());
        let client: Arc<dyn HttpClient> = sites.clone();
        let market = block_on(fetch_market_at(&client, LEAGUE, &cache_dir.0, NOW)).unwrap();
        let down: Arc<dyn HttpClient> = Arc::new(Sites {
            cdn_down: true,
            ..Sites::default()
        });
        let mut tried = market.clone();
        tried.add_week(&block_on(fetch_week_at(&down, LEAGUE, &cache_dir.0, NOW)));
        assert_eq!(tried, market);
        assert!(tried.week_wanted("sanguine-iron"));
    }
}
