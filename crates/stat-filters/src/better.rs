//! Which way a mod stat's roll is better, for the few stats where it isn't "higher": EE2's
//! `StatBetter` -- `stats.ndjson`'s `better`, -1 (`NegativeRoll`) or 0 (`NotComparable`) --
//! keyed by trade stat hash, the id past its `explicit.`/`implicit.`/... domain, since EE2 gives
//! a stat one direction whatever its domain. Taken on 2026-09-23 from EE2's
//! `renderer/public/data/en/stats.ndjson` (commit 0c9c9ba017b1b9b0a3779fe7f8700255753e2e39, MIT:
//! see `crates/poe2-oracle/assets/data/NOTICE`): 15 of its 21 `NegativeRoll` hashes and its 10
//! `NotComparable` ones, of 2526 stats. `You take #% of damage from Blocked Hits while Blocking`
//! joined them from commit 10711b2289affef214e59d428c82c3834fcffdc7 (2026-12-17), where EE2 first
//! rolls it the other way round, as it always did `You take #% of damage from Blocked Hits`.
//!
//! EE2 rolls a stat in the game's own terms, this crate in the trade catalog's: the parser reads
//! an item line against the catalog's text (`item-parser`'s `catalog_match`), negating only a
//! line worded the other way round. Where the catalog words a stat the good way round -- `#%
//! reduced Flask Charges used`, not the game's `increased` -- a bigger number is a better roll
//! here, so EE2's six such `NegativeRoll` stats are left out: both charm and flask charges
//! used, ignite, chill and shock on you, and `#% less Damage taken if you have not been Hit
//! Recently` (EE2 flags the first three `trade.inverted`; the live catalog words all six so).

use std::ops::RangeInclusive;

use crate::RollBound;

/// Stats a lower roll is better on (`NegativeRoll`). "Require 4 fewer enemies to be Surrounded"
/// is `Require # additional enemies to be Surrounded` at -4, and a listing at -2 is worse.
const LOWER: [&str; 16] = [
    "stat_3423694372", // #% chance to be inflicted with Bleeding when Hit
    "stat_3639275092", // #% increased Attribute Requirements
    "stat_388617051",  // #% increased Charges per use
    "stat_3691641145", // #% increased Damage taken
    "stat_1692879867", // #% increased Duration of Bleeding on You
    "stat_2920970371", // #% increased Duration of Curses on you
    "stat_3096446459", // #% increased Merchant Prices
    "stat_2590797182", // #% increased Movement Speed Penalty from using Skills while moving
    "stat_924253255",  // #% increased Slowing Potency of Debuffs on You
    "stat_978111083",  // #% increased Slowing Potency of Debuffs on You (sanctum)
    "stat_1345835998", // Deferring Favours at Ritual Altars in Map costs #% increased Tribute
    "stat_2267564181", // Require # additional enemies to be Surrounded
    "stat_2282052746", // Rerolling Favours at Ritual Altars in Map costs #% increased Tribute
    "stat_396200591",  // Skills have # seconds to Cooldown
    "stat_2905515354", // You take #% of damage from Blocked Hits
    "stat_3694078435", // You take #% of damage from Blocked Hits while Blocking
];

/// Stats whose number compares to nothing (`NotComparable`): it names something -- a timeless
/// jewel's legend, the ring a jewel affects -- and is searched exactly.
const EXACT: [&str; 10] = [
    "stat_2954116742",    // Allocates #
    "stat_3418580811|21", // Remembrancing # songworthy deeds by the line of Vorana
    "stat_3418580811|22", // Remembrancing # songworthy deeds by the line of Medved
    "stat_3418580811|23", // Remembrancing # songworthy deeds by the line of Olroth
    "stat_3418580811|24", // Glorifying the defilement of # souls in tribute to Amanamu
    "stat_3418580811|25", // Glorifying the defilement of # souls in tribute to Kulemak
    "stat_3418580811|26", // Glorifying the defilement of # souls in tribute to Kurgal
    "stat_3418580811|27", // Glorifying the defilement of # souls in tribute to Tecrod
    "stat_3418580811|28", // Glorifying the defilement of # souls in tribute to Ulaman
    "stat_3642528642",    // Only affects Passives in # Ring
];

/// Which bound a search presets on a row of `trade_id`'s stat, as EE2's `filterFillMinMax`
/// (`create-stat-filters.ts:597-613`) and PoE Overlay II's `gQ` do: a minimum for a stat a higher
/// roll is better on, a maximum for one a lower roll is better on, both at the roll for a stat
/// with nothing to compare. A `fixed` roll -- one its mods can roll at no other number -- is
/// searched at itself whatever the search profile's range.
pub(crate) fn bound(trade_id: &str, fixed: bool) -> RollBound {
    let hash = trade_id.split_once('.').map_or(trade_id, |(_, hash)| hash);
    if EXACT.contains(&hash) {
        RollBound::Exactly
    } else if LOWER.contains(&hash) {
        if fixed {
            RollBound::AtMost
        } else {
            RollBound::Lower
        }
    } else if fixed {
        RollBound::AtLeast
    } else {
        RollBound::Higher
    }
}

/// How far `value` is up the `range` its mods roll, from 0 at the end `bound` calls the worse one
/// to 1 at the better (`SearchFilterRoll::share`). A stat its mods roll at one number is at 0, as
/// every copy has it so, unless corruption moved this one past that number; where only the same
/// number matches, few copies have it.
pub(crate) fn share(value: f64, range: RangeInclusive<f64>, bound: RollBound) -> f64 {
    let (low, high) = range.into_inner();
    let (worse, better) = match bound {
        RollBound::Exactly => return 1.0,
        RollBound::Lower | RollBound::AtMost => (high, low),
        RollBound::Higher | RollBound::AtLeast | RollBound::AtLeastCapped(_) => (low, high),
    };
    if worse == better {
        let past = value != better && (value > better) == (bound != RollBound::AtMost);
        return f64::from(u8::from(past));
    }
    ((value - worse) / (better - worse)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roll_is_placed_from_its_worse_end_to_its_better() {
        for (value, range, bound, placed) in [
            (146.0, 100.0..=150.0, RollBound::Higher, 0.92),
            // A lower roll is better: 20% increased Attribute Requirements of 20 to 40.
            (20.0, 20.0..=40.0, RollBound::Lower, 1.0),
            (35.0, 20.0..=40.0, RollBound::Lower, 0.25),
            // What an item's catalysts raise past the range is no better than its best.
            (32.0, 15.0..=30.0, RollBound::Higher, 1.0),
            // Every copy has a fixed one, or better, unless corruption moved this one up.
            (3.0, 3.0..=3.0, RollBound::AtLeast, 0.0),
            (2.0, 3.0..=3.0, RollBound::AtLeast, 0.0),
            (4.0, 3.0..=3.0, RollBound::AtLeast, 1.0),
            (2.0, 3.0..=3.0, RollBound::AtMost, 1.0),
            // A number that names something matches itself alone.
            (7000.0, 100.0..=8000.0, RollBound::Exactly, 1.0),
        ] {
            let share = share(value, range.clone(), bound);
            assert!(
                (share - placed).abs() < 1e-9,
                "{value} of {range:?}: {share}"
            );
        }
    }
}
