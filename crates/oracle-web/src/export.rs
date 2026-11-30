//! `oracle-web export --days N`: the raw rows of the last days, and the counters, as one JSON
//! object -- what the hive's archive takes out of Redis before the rows expire (120 days after
//! their day).
//!
//! `{"generated_at":"2026-11-30T09:10:00Z","days":[{"day":"2026-11-30","usage":[{"install":"…",
//! "installed":"2026-11-20","version":"0.2.8","lang":"ru","game_minutes":95,"counts":{…}},…],
//! "uninstalls":[{"install":"…","installed":"2026-11-02","version":"0.2.7"},…],"site":[{
//! "visitor":"…","pages":3,"source":"reddit","lang":"ru","downloaded":false,"new":true},…]},…],
//! "counters":{…}}`: today in Moscow first, then each day before it, each day's rows sorted by id;
//! `counters` is exactly what `oracle-web stats --days N` prints ([`Readout`]). The rows are
//! [`crate::rows`]'s, the id of the install or the visitor beside each one's fields.

use oracle_protocol::Day;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use crate::moscow;
use crate::rows::{InstallDay, Kind, SiteDay, Uninstalled};
use crate::stats::{self, Readout};
use crate::store::Store;

/// What `oracle-web export` prints.
#[derive(Serialize)]
pub struct Export {
    /// When the rows and the counters were read, in UTC.
    generated_at: String,
    /// Today in Moscow first, then each day before it.
    days: Vec<DayRows>,
    /// The counters of the same days and the weeks they touch, as `oracle-web stats` prints them.
    counters: Readout,
}

/// The rows of one day.
#[derive(Serialize)]
struct DayRows {
    day: Day,
    /// The numbers the installs reported for the day.
    usage: Vec<UsageRow>,
    /// The installs whose uninstaller said so that day.
    uninstalls: Vec<UninstallRow>,
    /// The site's visitors of the day.
    site: Vec<VisitorRow>,
}

#[derive(Serialize)]
struct UsageRow {
    install: String,
    #[serde(flatten)]
    row: InstallDay,
}

#[derive(Serialize)]
struct UninstallRow {
    install: String,
    #[serde(flatten)]
    row: Uninstalled,
}

#[derive(Serialize)]
struct VisitorRow {
    visitor: String,
    #[serde(flatten)]
    row: SiteDay,
}

/// The rows and the counters of the Moscow day of `now` and the `days - 1` days before it, from
/// `store`; `None` when Redis fails. A row that can't be read -- none the service wrote -- is left
/// out, and the log says so.
pub async fn read_out(store: &Store, days: u32, now: i64) -> Option<Export> {
    let today = Day::of(now);
    let mut listed = Vec::new();
    for back in 0..i64::from(days) {
        let day = today.minus(back);
        listed.push(DayRows {
            day,
            usage: rows(store, Kind::Usage, day, now)
                .await?
                .into_iter()
                .map(|(install, row)| UsageRow { install, row })
                .collect(),
            uninstalls: rows(store, Kind::Uninstall, day, now)
                .await?
                .into_iter()
                .map(|(install, row)| UninstallRow { install, row })
                .collect(),
            site: rows(store, Kind::Site, day, now)
                .await?
                .into_iter()
                .map(|(visitor, row)| VisitorRow { visitor, row })
                .collect(),
        });
    }
    Some(Export {
        generated_at: moscow::rfc3339(now),
        days: listed,
        counters: stats::read_out(store, days, now).await?,
    })
}

/// The rows of `kind` of `day`, sorted by id, each read as a `T`.
async fn rows<T: DeserializeOwned>(
    store: &Store,
    kind: Kind,
    day: Day,
    now: i64,
) -> Option<Vec<(String, T)>> {
    let hash = store.hash(&kind.key(day), now).await?;
    Some(
        hash.into_iter()
            .filter_map(|(id, json)| match serde_json::from_str(&json) {
                Ok(row) => Some((id, row)),
                Err(error) => {
                    // Never the id: it names an install or a visitor.
                    warn!(%error, ?kind, %day, "a row can't be read; it is left out of the export");
                    None
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};

    use super::*;
    use crate::rows::{self, Visit};
    use crate::stats::Stat;
    use crate::store::Slot;

    /// 2026-09-26 12:00 in Moscow.
    const NOON: i64 = 1_790_413_200;

    fn slot<'a>(key: &'a str, field: &'a str, day: Day) -> Slot<'a> {
        Slot {
            key,
            field,
            expires_at: rows::expires_at(day),
            max_rows: rows::MAX_ROWS,
        }
    }

    fn usage(day: Day, minutes: u32, counts: &[(&str, u32)]) -> InstallDay {
        InstallDay {
            installed: day.minus(9),
            version: "0.2.8".to_owned(),
            lang: "ru".to_owned(),
            game_minutes: minutes,
            counts: counts
                .iter()
                .map(|(name, number)| ((*name).to_owned(), *number))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    /// A store with two days of rows and counters: today's and yesterday's.
    async fn store_with_rows() -> Store {
        let store = Store::memory();
        let today = Day::of(NOON);
        let yesterday = today.minus(1);
        for (day, install, minutes, counts) in [
            (
                today,
                "bbbbbbbb-2222-4222-8222-222222222222",
                40,
                &[("price_check", 7)][..],
            ),
            (
                today,
                "aaaaaaaa-1111-4111-8111-111111111111",
                95,
                &[("price_check", 41), ("start", 2)],
            ),
            (
                yesterday,
                "aaaaaaaa-1111-4111-8111-111111111111",
                60,
                &[("start", 1)],
            ),
        ] {
            let key = Kind::Usage.key(day);
            let put = store
                .merge_usage(
                    &slot(&key, install, day),
                    &usage(day, minutes, counts),
                    NOON,
                )
                .await;
            assert_eq!(put, Some(crate::store::Put::Stored));
        }
        let key = Kind::Uninstall.key(today);
        let gone = Uninstalled {
            installed: today.minus(40),
            version: "0.2.7".to_owned(),
        };
        store
            .put_uninstall(
                &slot(&key, "cccccccc-3333-4333-8333-333333333333", today),
                &gone,
                NOON,
            )
            .await;
        let key = Kind::Site.key(today);
        let budget = crate::limits::new_visitors("203.0.113.1", NOON);
        for (visitor, source, lang) in [
            ("ffffffffffffffffffffffffffffffff", "direct", "en"),
            ("00000000000000000000000000000001", "reddit", "ru"),
        ] {
            let visit = Visit {
                pages: 2,
                source,
                lang: Some(lang),
                downloaded: visitor.starts_with('0'),
                new: true,
            };
            store
                .merge_visit(&slot(&key, visitor, today), &visit, &budget, NOON)
                .await;
        }
        for write in [Stat::PageView.write(NOON), Stat::BotPageView.write(NOON)] {
            store.record(&[write], NOON).await;
        }
        store
    }

    #[tokio::test]
    async fn the_export_holds_each_days_rows_sorted_by_id_and_the_counters_stats_prints() {
        let store = store_with_rows().await;
        let export = read_out(&store, 2, NOON).await.unwrap();
        let export: Value = serde_json::to_value(export).unwrap();
        assert_eq!(export["generated_at"], "2026-09-26T09:00:00Z");
        let days = export["days"].as_array().unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days[0]["day"], "2026-09-26");
        assert_eq!(days[1]["day"], "2026-09-25");
        assert_eq!(
            days[0]["usage"],
            json!([
                {
                    "install": "aaaaaaaa-1111-4111-8111-111111111111",
                    "installed": "2026-09-17",
                    "version": "0.2.8",
                    "lang": "ru",
                    "game_minutes": 95,
                    "counts": {"price_check": 41, "start": 2},
                },
                {
                    "install": "bbbbbbbb-2222-4222-8222-222222222222",
                    "installed": "2026-09-17",
                    "version": "0.2.8",
                    "lang": "ru",
                    "game_minutes": 40,
                    "counts": {"price_check": 7},
                },
            ])
        );
        assert_eq!(
            days[0]["uninstalls"],
            json!([{
                "install": "cccccccc-3333-4333-8333-333333333333",
                "installed": "2026-08-17",
                "version": "0.2.7",
            }])
        );
        assert_eq!(
            days[0]["site"],
            json!([
                {
                    "visitor": "00000000000000000000000000000001",
                    "pages": 2,
                    "source": "reddit",
                    "lang": "ru",
                    "downloaded": true,
                    "new": true,
                },
                {
                    "visitor": "ffffffffffffffffffffffffffffffff",
                    "pages": 2,
                    "source": "direct",
                    "lang": "en",
                    "downloaded": false,
                    "new": true,
                },
            ])
        );
        // Yesterday has the one install's day and nothing else.
        assert_eq!(days[1]["usage"].as_array().unwrap().len(), 1);
        assert_eq!(days[1]["usage"][0]["game_minutes"], 60);
        assert_eq!(days[1]["uninstalls"], json!([]));
        assert_eq!(days[1]["site"], json!([]));
        // The counters are what `stats` prints for the same days, to the letter.
        let stats = stats::read_out(&store, 2, NOON).await.unwrap();
        assert_eq!(export["counters"], serde_json::to_value(stats).unwrap());
        assert_eq!(export["counters"]["days"][0]["counts"]["page_view"], 1);
        assert_eq!(export["counters"]["days"][0]["counts"]["bot_page_view"], 1);
    }

    #[tokio::test]
    async fn one_day_is_today_alone_and_a_row_nobody_could_have_written_is_left_out() {
        let store = store_with_rows().await;
        let today = Day::of(NOON);
        // A hash that holds a row that is no row, beside a good one.
        let key = Kind::Usage.key(today);
        let broken = slot(&key, "dddddddd-4444-4444-8444-444444444444", today);
        store.put_raw(&broken, "{broken", NOON);
        let export = read_out(&store, 1, NOON).await.unwrap();
        let export: Value = serde_json::to_value(export).unwrap();
        assert_eq!(export["days"].as_array().unwrap().len(), 1);
        assert_eq!(export["days"][0]["day"], "2026-09-26");
        let installs: Vec<&str> = export["days"][0]["usage"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["install"].as_str().unwrap())
            .collect();
        assert_eq!(
            installs,
            [
                "aaaaaaaa-1111-4111-8111-111111111111",
                "bbbbbbbb-2222-4222-8222-222222222222",
            ]
        );
        assert_eq!(export["counters"]["days"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_empty_store_exports_empty_days() {
        let export = read_out(&Store::memory(), 3, NOON).await.unwrap();
        let export: Value = serde_json::to_value(export).unwrap();
        let days = export["days"].as_array().unwrap();
        assert_eq!(
            days.iter()
                .map(|day| day["day"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["2026-09-26", "2026-09-25", "2026-09-24"]
        );
        for day in days {
            assert_eq!(day["usage"], json!([]));
            assert_eq!(day["uninstalls"], json!([]));
            assert_eq!(day["site"], json!([]));
        }
    }
}
