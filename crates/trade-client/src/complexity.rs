//! How complex the trade site finds a filtered search, and a lighter one for when it takes no more.
//!
//! The site counts a search's parts and refuses one past a limit (`TradeApiError::is_too_complex`),
//! which it doesn't tell and moves without a word: from 05:36 UTC on 2026-12-30 it took no more
//! than 50 from a player who isn't signed in, while the usual check of a rare item or a unique is
//! 75 to 105 -- refused even with every row unchecked. So the app counts too ([`of`]), learns from
//! the site's answers how much it takes ([`Gauge`]), and keeps within that what tells most about an
//! item's price ([`lighten`]).

use std::time::{Duration, Instant};

use serde_json::Value;
use stat_filters::{FilterTag, SearchFilter};

use crate::{ListingStatus, RarityFilter, SearchScope, StatMatch, filtered_search_request};

/// What the site has taken even at its strictest: 50 went through and 55 didn't on 2026-12-30, for
/// a player who isn't signed in.
pub const STRICTEST: u32 = 50;

/// How long a refusal is remembered: the site moves its limit without a word, so after this a
/// search goes out whole again.
const REMEMBERED: Duration = Duration::from_secs(30 * 60);

/// The complexity the site gives the search request `body`, which its answer names for a search it
/// takes (`complexity`). Worked out from thirty of its answers on 2026-12-30: 20 for any search,
/// and 5 for each part it has -- a name, a type, filters at all, every group of them and every
/// filter in it, every stat, and a group of stats that isn't a plain `and`. What is disabled is
/// free.
pub fn of(body: &Value) -> u32 {
    const PART: u32 = 5;
    let query = &body["query"];
    let on = |part: &&Value| part["disabled"] != Value::Bool(true);
    let named = ["name", "type"]
        .into_iter()
        .filter(|&key| query[key].is_string())
        .count() as u32;
    let groups = query["filters"].as_object().into_iter().flatten();
    let groups: u32 = groups
        .filter_map(|(_, group)| group["filters"].as_object())
        .filter(|group| !group.is_empty())
        .map(|group| 1 + group.len() as u32)
        .sum();
    let filters = groups + u32::from(groups > 0);
    let stats = query["stats"].as_array().into_iter().flatten().filter(on);
    let stats: u32 = stats
        .map(|group| {
            let entries = group["filters"].as_array().into_iter().flatten();
            match entries.filter(on).count() as u32 {
                0 => 0,
                entries => entries + u32::from(group["type"] != "and"),
            }
        })
        .sum();
    20 + PART * (named + filters + stats)
}

/// The complexity of the search of `filters` in `scope` ([`of`]).
pub fn of_search(scope: &SearchScope, filters: &[SearchFilter], status: ListingStatus) -> u32 {
    of(&filtered_search_request(scope, filters, status))
}

/// A search with some of its parts left out ([`lighten`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    pub scope: SearchScope,
    /// The search's rows, those left out unchecked.
    pub filters: Vec<SearchFilter>,
    /// What it leaves out that can change the price it finds, in the order of [`LeftOut`], the
    /// rows from the one that tells most.
    pub left_out: Vec<LeftOut>,
}

/// Something a lighter search doesn't ask for, as the player should know: which other listings may
/// be among those it finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    /// `MiscChoices::corrupted`, and what the search asked.
    Corrupted(bool),
    /// `MiscChoices::fractured`, and what the search asked.
    Fractured(bool),
    /// `MiscChoices::mutated`, and what the search asked.
    Mutated(bool),
    /// The checked row at this place.
    Row(usize),
}

/// A part a search can go without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// What changes no listing found (`SearchScope::light`).
    Folding,
    Row(usize),
    Sanctified,
    Mirrored,
    /// That the item is rare: listings that aren't seldom have its modifiers. Of another rarity
    /// only where nothing else gives way, as that says what the item is.
    Rarity,
    Corrupted,
    Fractured,
    Mutated,
}

/// The search of `filters` in `scope` made no more complex than `limit`; `None` for one that keeps
/// within it as it is.
///
/// What an item is -- its name, base or category, a gem's or a waystone's level -- always stays.
/// Of the rest the search takes back what tells most about the price first, as long as it fits:
/// the checked rows by their worth (`SearchFilter::worth`), then the filters on an item's state by
/// what they did to live listings on 2026-12-30. Of 57,739 amulets with +3 to Level of all Spell
/// Skills 55 % were fractured, and sold from 60 exalted while the others did from 100; 1 % were
/// corrupted. Of 25,546 shields with 161 life 9 % were fractured, 6 % corrupted and four unique.
/// Mirrored and sanctified listings are few and never the cheapest. A cultivated unique is another
/// item for its price, but most uniques have few such copies or none, and a search by their
/// modifiers leaves most of those out.
///
/// A search by category alone says nothing of the item: where none of its rows fits, the best one
/// goes in for the rarity.
pub fn lighten(
    scope: &SearchScope,
    filters: &[SearchFilter],
    status: ListingStatus,
    limit: u32,
) -> Option<Light> {
    if of_search(scope, filters, status) <= limit {
        return None;
    }
    let mut rows: Vec<(f64, usize)> = filters
        .iter()
        .enumerate()
        .filter(|(_, filter)| filter.enabled && filter.searchable())
        .map(|(row, filter)| (filter.worth(), row))
        .collect();
    // Of rows worth the same, the one listed first tells more.
    rows.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let telling = rows.partition_point(|&(worth, _)| worth <= 0.0);
    let parts_of = |rows: &[(f64, usize)]| rows.iter().map(|&(_, row)| Part::Row(row)).collect();
    let (idle, telling): (Vec<Part>, Vec<Part>) =
        (parts_of(&rows[..telling]), parts_of(&rows[telling..]));
    let misc = &scope.misc;
    let rare = matches!(
        scope.rarity,
        Some(RarityFilter::Rare | RarityFilter::NonUnique)
    );
    let state = [
        (Part::Sanctified, misc.sanctified.is_some()),
        (Part::Mirrored, misc.mirrored.is_some()),
        (Part::Rarity, rare),
        (Part::Corrupted, misc.corrupted.is_some()),
        (Part::Fractured, misc.fractured.is_some()),
        (Part::Mutated, misc.mutated.is_some()),
    ];
    // From what tells least to what tells most.
    let mut parts = vec![Part::Folding];
    parts.extend(idle);
    parts.extend(state.iter().filter(|(_, set)| *set).map(|&(part, _)| part));
    parts.extend(&telling);

    let mut left_out = parts.clone();
    for part in parts.iter().rev() {
        let mut fewer = left_out.clone();
        fewer.retain(|left| left != part);
        let (scope, filters) = without(scope, filters, &fewer);
        if of_search(&scope, &filters, status) <= limit {
            left_out = fewer;
        }
    }
    if scope.name.is_none()
        && scope.base_type.is_none()
        && telling.iter().all(|row| left_out.contains(row))
        && let Some(best) = telling.last()
    {
        left_out.retain(|part| part != best);
        left_out.push(Part::Rarity);
    }

    let (light_scope, light_filters) = without(scope, filters, &left_out);
    let mut told: Vec<LeftOut> = [
        (Part::Corrupted, misc.corrupted.map(LeftOut::Corrupted)),
        // No unique is fractured.
        (
            Part::Fractured,
            misc.fractured
                .filter(|_| scope.name.is_none())
                .map(LeftOut::Fractured),
        ),
        (Part::Mutated, misc.mutated.map(LeftOut::Mutated)),
    ]
    .into_iter()
    .filter(|(part, _)| left_out.contains(part))
    .filter_map(|(_, told)| told)
    .collect();
    told.extend(left_out.iter().rev().filter_map(|part| match part {
        Part::Row(row) => Some(LeftOut::Row(*row)),
        _ => None,
    }));
    Some(Light {
        scope: light_scope,
        filters: light_filters,
        left_out: told,
    })
}

/// The search of `filters` in `scope` without `parts`. A relaxed one asks for as many rows fewer
/// as it has (`StatMatch::AtLeast`): all but one of them stays all but one.
fn without(
    scope: &SearchScope,
    filters: &[SearchFilter],
    parts: &[Part],
) -> (SearchScope, Vec<SearchFilter>) {
    let mut scope = scope.clone();
    let mut filters = filters.to_vec();
    for part in parts {
        match *part {
            Part::Folding => scope.light = true,
            Part::Row(row) => {
                filters[row].enabled = false;
                if let StatMatch::AtLeast(least) = &mut scope.stat_match
                    && filters[row].tag != FilterTag::Property
                {
                    *least = (*least - 1).max(1);
                }
            }
            Part::Sanctified => scope.misc.sanctified = None,
            Part::Mirrored => scope.misc.mirrored = None,
            Part::Rarity => scope.rarity = None,
            Part::Corrupted => scope.misc.corrupted = None,
            Part::Fractured => scope.misc.fractured = None,
            Part::Mutated => scope.misc.mutated = None,
        }
    }
    (scope, filters)
}

/// How complex a search the site takes now, as its answers tell.
#[derive(Debug, Clone)]
pub struct Gauge {
    /// The most complex search it is known to take.
    takes: u32,
    /// The least complex search it refused lately, and when it refused one last.
    refused: Option<(u32, Instant)>,
}

impl Default for Gauge {
    fn default() -> Self {
        Gauge {
            takes: STRICTEST,
            refused: None,
        }
    }
}

impl Gauge {
    /// What a search of this `complexity` has to be kept within to be taken at `now`: `None`
    /// unless the site refused one no more complex lately. One between what it takes and what it
    /// refused is worth a try.
    pub fn limit(&self, complexity: u32, now: Instant) -> Option<u32> {
        self.refused_lately(now)
            .filter(|&least| complexity >= least)
            .map(|_| self.takes)
    }

    /// The site took a search of this `complexity`.
    pub fn took(&mut self, complexity: u32) {
        self.takes = self.takes.max(complexity);
        if self.refused.is_some_and(|(least, _)| complexity >= least) {
            self.refused = None;
        }
    }

    /// The site refused a search of this `complexity` at `now`. One no more complex than it took
    /// before means its limit has come down: to the strictest known, or lower still.
    pub fn refused(&mut self, complexity: u32, now: Instant) {
        if complexity <= self.takes {
            self.takes = if complexity > STRICTEST {
                STRICTEST
            } else {
                complexity.saturating_sub(5)
            };
        }
        let least = self
            .refused_lately(now)
            .map_or(complexity, |least| least.min(complexity));
        self.refused = Some((least, now));
    }

    fn refused_lately(&self, now: Instant) -> Option<u32> {
        self.refused
            .filter(|&(_, when)| now.saturating_duration_since(when) < REMEMBERED)
            .map(|(least, _)| least)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::PriceCurrency;

    #[test]
    fn a_search_is_as_complex_as_the_site_says() {
        // The site's own `complexity` for each of these on 2026-12-30.
        let none = json!([{ "type": "and", "filters": [] }]);
        let and = |rows: Value| json!([{ "type": "and", "filters": rows }]);
        let row = |id: &str, disabled: bool| json!({ "id": id, "value": { "min": 40 }, "disabled": disabled });
        let life = "explicit.stat_3299347043";
        let resistance = "pseudo.pseudo_total_elemental_resistance";
        let shield = json!({ "filters": { "category": { "option": "armour.towershield" } } });
        let rare = json!({ "filters": {
            "category": { "option": "armour.towershield" }, "rarity": { "option": "rare" },
        } });
        let corrupted = |option: &str| json!({ "filters": { "corrupted": { "option": option } } });
        let off = json!({
            "type": "count", "value": { "min": 1 }, "disabled": true,
            "filters": [row(life, true), row(resistance, true)],
        });
        for (complexity, query) in [
            (25, json!({ "type": "Exalted Orb", "stats": none })),
            (
                30,
                json!({ "name": "Headhunter", "type": "Heavy Belt", "stats": none }),
            ),
            (
                45,
                json!({
                    "name": "The Adorned", "type": "Diamond", "stats": none,
                    "filters": { "misc_filters": corrupted("true") },
                }),
            ),
            (
                40,
                json!({
                    "name": "Adonia's Ego", "type": "Siphoning Wand",
                    "stats": and(json!([
                        { "id": "explicit.stat_1050105434", "value": { "min": 120, "max": 150 } },
                        { "id": "skill.power_siphon", "value": {} },
                    ])),
                }),
            ),
            (
                35,
                json!({ "stats": none, "filters": { "type_filters": shield } }),
            ),
            (
                40,
                json!({ "stats": none, "filters": { "type_filters": rare } }),
            ),
            (
                50,
                json!({ "stats": none, "filters": {
                    "type_filters": rare,
                    "trade_filters": { "filters": { "collapse": { "option": "true" } } },
                } }),
            ),
            (
                45,
                json!({ "stats": none, "filters": {
                    "type_filters": shield, "misc_filters": corrupted("false"),
                } }),
            ),
            (
                50,
                json!({ "stats": none, "filters": {
                    "type_filters": shield,
                    "misc_filters": { "filters": {
                        "corrupted": { "option": "false" }, "mirrored": { "option": "false" },
                    } },
                } }),
            ),
            (
                45,
                json!({ "stats": none, "filters": {
                    "type_filters": { "filters": { "category": { "option": "map.waystone" } } },
                    "map_filters": { "filters": { "map_tier": { "min": 15, "max": 15 } } },
                } }),
            ),
            (
                50,
                json!({
                    "stats": and(json!([row(life, false), row(resistance, false)])),
                    "filters": { "type_filters": rare },
                }),
            ),
            (
                45,
                json!({
                    "stats": [
                        { "type": "and", "filters": [row(life, false), row(resistance, true)] },
                        off,
                    ],
                    "filters": { "type_filters": rare },
                }),
            ),
            (
                50,
                json!({
                    "stats": [{
                        "type": "count", "value": { "min": 1 },
                        "filters": [row(life, false), row(resistance, false)],
                    }],
                    "filters": { "type_filters": shield },
                }),
            ),
        ] {
            assert_eq!(of(&json!({ "query": query })), complexity, "{query}");
        }
    }

    /// A checked row of one stat, worth `score` to the search.
    fn checked_row(id: &str, score: f64) -> SearchFilter {
        SearchFilter {
            trade_ids: vec![id.to_owned()],
            stat_ref: String::new(),
            display_text: String::new(),
            tag: FilterTag::Explicit,
            tier: None,
            roll: None,
            enabled: true,
            hidden: false,
            generation: None,
            inverted: false,
            score: Some(score),
            tier_info: None,
            weighted_sum: false,
            none_of: false,
            fractured_ids: Vec::new(),
            counted_in: Vec::new(),
        }
    }

    #[test]
    fn a_search_by_category_asks_for_the_best_row_before_the_rarity() {
        // A magic ring among listings in exalted orbs: the currency is the player's own choice, and
        // with it a search without a single row would already be all the site takes.
        let scope = SearchScope {
            category: Some("accessory.ring".to_owned()),
            rarity: Some(RarityFilter::Magic),
            price: PriceCurrency::Exalted,
            ..SearchScope::default()
        };
        let rows = [
            checked_row("explicit.stat_1", 3.5),
            checked_row("explicit.stat_2", 4.5),
        ];
        let light = lighten(&scope, &rows, ListingStatus::Securable, STRICTEST).expect("too much");
        assert_eq!(light.scope.price, PriceCurrency::Exalted);
        assert_eq!(light.scope.rarity, None);
        assert_eq!(light.left_out, [LeftOut::Row(0)]);
        assert_eq!(
            of_search(&light.scope, &light.filters, ListingStatus::Securable),
            STRICTEST
        );
    }

    #[test]
    fn a_relaxed_search_stays_all_but_one_of_the_rows_it_asks_for() {
        let scope = SearchScope {
            category: Some("armour.helmet".to_owned()),
            stat_match: StatMatch::AtLeast(3),
            ..SearchScope::default()
        };
        let rows = [3.1, 5.0, 4.0, 3.5].map(|score| checked_row("explicit.stat_1", score));
        let light = lighten(&scope, &rows, ListingStatus::Securable, STRICTEST).expect("too much");
        assert_eq!(light.left_out, [LeftOut::Row(3), LeftOut::Row(0)]);
        assert_eq!(light.scope.stat_match, StatMatch::AtLeast(1));
    }

    #[test]
    fn a_refusal_keeps_searches_within_what_the_site_takes_for_a_while() {
        let start = Instant::now();
        let later = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let mut gauge = Gauge::default();
        gauge.took(95);
        assert_eq!(gauge.limit(130, start), None, "nothing was refused");
        // One past the site's usual limit: a lighter one still goes as it is.
        gauge.refused(130, start);
        assert_eq!(gauge.limit(130, later(1)), Some(95));
        assert_eq!(gauge.limit(105, later(1)), None);
        // It refuses what it used to take: the limit came down.
        gauge.refused(95, later(2));
        assert_eq!(gauge.limit(95, later(3)), Some(STRICTEST));
        assert_eq!(gauge.limit(130, later(3)), Some(STRICTEST));
        // What lies between is tried, and taken from then on.
        assert_eq!(gauge.limit(70, later(3)), None);
        gauge.took(70);
        assert_eq!(gauge.limit(95, later(4)), Some(70));
        // Half an hour after the last refusal a search goes out whole again.
        assert_eq!(gauge.limit(95, later(33)), None);
        gauge.took(95);
        assert_eq!(gauge.limit(130, later(34)), None);
    }

    #[test]
    fn a_limit_lower_than_ever_is_followed_down() {
        let now = Instant::now();
        let mut gauge = Gauge::default();
        gauge.refused(85, now);
        assert_eq!(gauge.limit(85, now), Some(50));
        gauge.refused(50, now);
        assert_eq!(gauge.limit(85, now), Some(45));
        assert_eq!(gauge.limit(45, now), None);
        gauge.took(45);
        assert_eq!(gauge.limit(50, now), Some(45));
    }
}
