//! The rows the service keeps per person, for the owner's own reading: one per install per day
//! (the numbers the app reports), one per uninstall, and one per site visitor per day.
//!
//! Each kind is a Redis hash named for its Moscow day, `oracle:usage:<YYYY-MM-DD>`,
//! `oracle:uninstall:<YYYY-MM-DD>` and `oracle:site:<YYYY-MM-DD>`: the install's or visitor's id is
//! the field, a JSON row the value. A hash expires [`KEEP_DAYS`] after its day, like the counters;
//! the hive's archive takes the rows out with `oracle-web export` before that.
//!
//! A row is one id's day told in pieces -- the app sends its running totals again and again, a
//! visitor loads pages one by one -- so a write is a merge into what the hash already holds, done
//! in one step (`crate::store`): by a Redis script, or under the lock without Redis. The two must
//! agree to the letter, and the merging rules are written here, in Rust, for the memory store and
//! the tests; the scripts say the same in Lua.
//!
//! No address and no User-Agent is in a row, or anywhere next to it.

use std::collections::BTreeMap;

use oracle_protocol::{Day, UsageCount, UsageReport};
use serde::{Deserialize, Serialize};

use crate::agent::Version;
use crate::stats::KEEP_DAYS;

/// The most rows one day's hash of a kind holds. Anyone can post a report under an id of their
/// own, and a visitor's id is whatever a browser sends back, so without a cap a script could grow
/// Redis without end: a row past it is not kept (the day's counters still count it). A real day
/// is a few thousand rows; the busiest, the launch of PoE2 1.0, a few tens of thousands.
pub const MAX_ROWS: usize = 100_000;

/// The kinds of day hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One install's numbers for the day, by install id.
    Usage,
    /// An install that was removed, by install id, under the day the uninstaller said so.
    Uninstall,
    /// One site visitor's day, by visitor id.
    Site,
}

impl Kind {
    /// The hash of `day`: `oracle:usage:2026-11-30`.
    pub fn key(self, day: Day) -> String {
        let name = match self {
            Kind::Usage => "usage",
            Kind::Uninstall => "uninstall",
            Kind::Site => "site",
        };
        format!("oracle:{name}:{day}")
    }
}

/// When the hashes of `day` expire (Unix seconds): [`KEEP_DAYS`] after the day ends.
pub fn expires_at(day: Day) -> i64 {
    day.end() + KEEP_DAYS * Day::SECS
}

/// One install's day, as `oracle:usage:<day>` keeps it under the install's id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct InstallDay {
    /// The day the install began.
    pub installed: Day,
    /// The version the install ran last that day: a published release's, else `other`.
    pub version: String,
    /// The interface language, `en` or `ru`.
    pub lang: String,
    /// Minutes the app ran with the game running.
    pub game_minutes: u32,
    /// What the app counted, by the name of a count the service knows; any other name is dropped.
    pub counts: BTreeMap<String, u32>,
}

impl InstallDay {
    /// The row `report` says, `version` being its version as a counter's name has it
    /// ([`Version::bound`]).
    pub fn of(report: &UsageReport, version: Version) -> InstallDay {
        InstallDay {
            installed: report.installed,
            version: version.to_string(),
            lang: report.lang.clone(),
            game_minutes: report.game_minutes,
            counts: report
                .counts
                .iter()
                .filter(|(name, _)| UsageCount::of(name).is_some())
                .map(|(name, &number)| (name.clone(), number))
                .collect(),
        }
    }

    /// The row once `later`, a report of the same day that came after, has been told: of each
    /// number the largest -- a report holds the day's totals so far, so a number never goes down,
    /// and a report that arrives late or twice can't take one back -- and of the version and the
    /// language the later one's. The install began on the earliest day anyone said.
    pub fn merged(self, later: InstallDay) -> InstallDay {
        let mut counts = self.counts;
        for (name, number) in later.counts {
            let kept = counts.entry(name).or_insert(0);
            *kept = (*kept).max(number);
        }
        InstallDay {
            installed: self.installed.min(later.installed),
            version: later.version,
            lang: later.lang,
            game_minutes: self.game_minutes.max(later.game_minutes),
            counts,
        }
    }
}

/// An install that was removed, as `oracle:uninstall:<day>` keeps it under the install's id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Uninstalled {
    /// The day the install began.
    pub installed: Day,
    /// The version that was installed: a published release's, else `other`.
    pub version: String,
}

/// What one request adds to its visitor's day: a page loaded, or the installer downloaded.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    /// Pages loaded: 1, or 0 for a download that no page of the day came before.
    pub pages: u32,
    /// Where the visitor came from: a landing tag, a group of referring sites, or `direct`
    /// ([`crate::visitors::source`]).
    pub source: &'static str,
    /// The language of the page loaded, `en` or `ru`; none for a download, which leaves the
    /// day's language as it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<&'static str>,
    /// The installer was downloaded.
    pub downloaded: bool,
    /// The request came with no visitor cookie of ours, or with one we couldn't read.
    pub new: bool,
}

/// One site visitor's day, as `oracle:site:<day>` keeps it under the visitor's id.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SiteDay {
    /// Pages loaded that day.
    pub pages: u32,
    /// Where the visitor came from at their first page of the day.
    pub source: String,
    /// The language of the last page they loaded, `en` or `ru`.
    pub lang: String,
    /// The installer was downloaded that day.
    pub downloaded: bool,
    /// Some request of the day came without a visitor cookie of ours: the first visit, or the
    /// cookie was gone.
    pub new: bool,
}

impl SiteDay {
    /// The day of a visitor whose first request of it is `visit`.
    pub fn first(visit: &Visit) -> SiteDay {
        SiteDay {
            pages: visit.pages,
            source: visit.source.to_owned(),
            lang: visit.lang.unwrap_or("en").to_owned(),
            downloaded: visit.downloaded,
            new: visit.new,
        }
    }

    /// The day once `visit` has been added: pages summed; the source the first page's -- a day
    /// that so far holds no page, only a download, takes the next visit's; the language the latest
    /// page's; downloaded and new once either was.
    pub fn merged(self, visit: &Visit) -> SiteDay {
        SiteDay {
            pages: self.pages.saturating_add(visit.pages),
            source: if self.pages > 0 {
                self.source
            } else {
                visit.source.to_owned()
            },
            lang: visit.lang.map_or(self.lang, str::to_owned),
            downloaded: self.downloaded || visit.downloaded,
            new: self.new || visit.new,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

    fn row(minutes: u32, counts: &[(&str, u32)]) -> InstallDay {
        InstallDay {
            installed: day("2026-11-20"),
            version: "0.2.8".to_owned(),
            lang: "ru".to_owned(),
            game_minutes: minutes,
            counts: counts
                .iter()
                .map(|(name, number)| ((*name).to_owned(), *number))
                .collect(),
        }
    }

    #[test]
    fn the_hashes_are_named_for_their_day_and_outlive_it_by_120_days() {
        let monday = day("2026-11-30");
        assert_eq!(Kind::Usage.key(monday), "oracle:usage:2026-11-30");
        assert_eq!(Kind::Uninstall.key(monday), "oracle:uninstall:2026-11-30");
        assert_eq!(Kind::Site.key(monday), "oracle:site:2026-11-30");
        assert_eq!(expires_at(monday), monday.end() + 120 * Day::SECS);
        assert_eq!(expires_at(monday), expires_at(day("2026-11-30")));
    }

    #[test]
    fn a_later_report_never_takes_a_number_back() {
        let early = row(95, &[("price_check", 41), ("start", 2)]);
        let late = row(60, &[("price_check", 12), ("link_wiki", 3)]);
        // Told out of order, or twice: of each number the largest, whichever came last.
        for (kept, later) in [(early.clone(), late.clone()), (late.clone(), early.clone())] {
            let merged = kept.merged(later);
            assert_eq!(merged.game_minutes, 95);
            assert_eq!(
                merged.counts,
                BTreeMap::from([
                    ("link_wiki".to_owned(), 3),
                    ("price_check".to_owned(), 41),
                    ("start".to_owned(), 2),
                ])
            );
        }
        assert_eq!(early.clone().merged(early.clone()), early);
    }

    #[test]
    fn the_latest_report_names_the_version_and_the_language_and_the_earliest_the_install_day() {
        let mut first = row(10, &[]);
        first.version = "0.2.8".to_owned();
        first.lang = "ru".to_owned();
        let mut second = row(20, &[]);
        second.version = "0.2.9".to_owned();
        second.lang = "en".to_owned();
        second.installed = day("2026-11-18");
        let merged = first.merged(second);
        assert_eq!(merged.version, "0.2.9");
        assert_eq!(merged.lang, "en");
        assert_eq!(merged.installed, day("2026-11-18"));
    }

    #[test]
    fn a_report_keeps_only_the_counts_the_service_knows_and_the_versions_it_bounds() {
        let report = UsageReport {
            install: "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f".to_owned(),
            installed: day("2026-11-20"),
            day: day("2026-11-30"),
            version: "0.2.8".to_owned(),
            lang: "ru".to_owned(),
            game_minutes: 95,
            counts: BTreeMap::from([
                ("price_check".to_owned(), 41),
                ("future_feature".to_owned(), 7),
            ]),
        };
        let released = Version::bound(Some("0.2.8"), &["0.2.8".to_owned()]);
        let kept = InstallDay::of(&report, released);
        assert_eq!(kept.version, "0.2.8");
        assert_eq!(
            kept.counts,
            BTreeMap::from([("price_check".to_owned(), 41)])
        );
        assert_eq!(
            InstallDay::of(&report, Version::bound(Some("0.2.8"), &[])).version,
            "other"
        );
    }

    fn visit(pages: u32, source: &'static str, lang: Option<&'static str>) -> Visit {
        Visit {
            pages,
            source,
            lang,
            downloaded: false,
            new: false,
        }
    }

    #[test]
    fn a_visitors_day_sums_pages_and_keeps_the_first_source_and_the_last_language() {
        let mut day = SiteDay::first(&Visit {
            new: true,
            ..visit(1, "reddit", Some("en"))
        });
        day = day.merged(&visit(1, "direct", Some("ru")));
        day = day.merged(&visit(1, "search", Some("ru")));
        assert_eq!(
            day,
            SiteDay {
                pages: 3,
                source: "reddit".to_owned(),
                lang: "ru".to_owned(),
                downloaded: false,
                new: true,
            }
        );
    }

    #[test]
    fn a_download_marks_the_day_and_a_day_with_only_a_download_takes_its_source_from_the_page() {
        let download = Visit {
            downloaded: true,
            ..visit(0, "direct", None)
        };
        // After a page: the page's source and language stay.
        let page = SiteDay::first(&visit(1, "youtube", Some("ru")));
        let after = page.merged(&download);
        assert_eq!(
            (
                after.pages,
                after.source.as_str(),
                after.lang.as_str(),
                after.downloaded
            ),
            (1, "youtube", "ru", true)
        );
        // Before any page: a day of its own, English until a page says otherwise, whose source is
        // the first page's.
        let only = SiteDay::first(&download);
        assert_eq!((only.pages, only.lang.as_str()), (0, "en"));
        let then_page = only.merged(&visit(1, "steam", Some("ru")));
        assert_eq!(
            (
                then_page.pages,
                then_page.source.as_str(),
                then_page.lang.as_str(),
                then_page.downloaded
            ),
            (1, "steam", "ru", true)
        );
    }

    #[test]
    fn a_visit_without_a_language_leaves_it_out_of_its_json() {
        let json = serde_json::to_string(&visit(0, "direct", None)).unwrap();
        assert_eq!(
            json,
            r#"{"pages":0,"source":"direct","downloaded":false,"new":false}"#
        );
        let json = serde_json::to_string(&visit(1, "x", Some("ru"))).unwrap();
        assert!(json.contains(r#""lang":"ru""#), "{json}");
    }
}
