//! What the plates beside the rows of the game's Runeshape Combinations book say
//! (`ui::remnant_prices` shows them): what each row's reward sells for on the Currency Exchange,
//! which of the rows is worth most, and what's to be known about a price.
//!
//! A row is known by its runes (`rune_book`), and a few sets of them make more than one thing:
//!
//! - fourteen levels of the Thaumaturgic Flux, one for each span of area levels: the area's level
//!   says which, as the game's log has it (`xp_tracker::entered_area_level`);
//! - two different runes: the book has a row for each, alike but for the name, which isn't read.
//!   Both rows then say what the two sell for, from the cheaper to the dearer, or that one of
//!   them has no price.
//!
//! Pure, so it's tested on every target.

use trade_client::cx::{self, Market};
use trade_client::rates::PriceUnit;

use crate::i18n;
use crate::rune_book::{BookRow, Reward, RuneBook};
use crate::tr;

/// What one of an item sells for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sold {
    /// In divines; whether that's told by few trades.
    For { divines: f64, few_trades: bool },
    /// The exchange has it, but nobody traded it lately.
    NoTrades,
    /// The exchange doesn't have it.
    NotTraded,
}

/// What the item with metadata id `metadata_id` sells for. GGG's record of the last hours prices
/// it, else poe2scout (`Market::value_in_divines`) -- which for an item the record doesn't have is
/// a price from longer ago, so told by few trades; with the record out of reach altogether,
/// nothing says how few.
pub fn sold(market: &Market, metadata_id: &str) -> Sold {
    let Some(trade_id) = cx::trade_id(metadata_id) else {
        return Sold::NotTraded;
    };
    match market.value_in_divines(trade_id) {
        Some(divines) if divines > 0.0 => Sold::For {
            divines,
            few_trades: match market.price(trade_id) {
                Some(price) => price.units < cx::LIQUID_MIN,
                None => market.hours.is_some(),
            },
        },
        _ => Sold::NoTrades,
    }
}

/// What a row's whole reward is worth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Worth {
    /// In divines, from `low` to `high`: the same but for a row that may be one of two things.
    Price {
        low: f64,
        high: f64,
        few_trades: bool,
        /// One of the things it may be has no price: it may be worth anything.
        or_unpriced: bool,
    },
    NoTrades,
    NotTraded,
}

/// A row of the open book, priced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PricedRow {
    /// `BookRow::middle`.
    pub middle: i32,
    pub worth: Worth,
    /// The dearest of the rows on screen -- of at least two that have a price.
    pub best: bool,
}

/// `rows`, those on screen, with what each is worth, one of each item going for what `sold` says
/// of its metadata id, in an area of level `area_level` if that's known.
pub fn price_rows<'a>(
    rows: impl IntoIterator<Item = &'a BookRow>,
    book: &RuneBook,
    area_level: Option<u32>,
    sold: impl Fn(&str) -> Sold,
) -> Vec<PricedRow> {
    let mut priced: Vec<PricedRow> = rows
        .into_iter()
        .filter_map(|row| {
            let combination = book.combination(row.combination)?;
            Some(PricedRow {
                middle: row.middle,
                worth: worth(&combination.rewards, area_level, &sold),
                best: false,
            })
        })
        .collect();
    // A row that may be one of two things counts as the cheaper: that much it's worth for sure --
    // if both have a price.
    let values: Vec<(usize, f64)> = priced
        .iter()
        .enumerate()
        .filter_map(|(index, row)| match row.worth {
            Worth::Price {
                low,
                or_unpriced: false,
                ..
            } => Some((index, low)),
            _ => None,
        })
        .collect();
    if values.len() > 1
        // The first of equals.
        && let Some(&(best, _)) = values.iter().rev().max_by(|(_, a), (_, b)| a.total_cmp(b))
    {
        priced[best].best = true;
    }
    priced
}

fn worth(rewards: &[Reward], area_level: Option<u32>, sold: impl Fn(&str) -> Sold) -> Worth {
    let offered = |reward: &&Reward| {
        area_level.is_none_or(|level| (reward.levels.0..=reward.levels.1).contains(&level))
    };
    let mut price: Option<(f64, f64, bool)> = None;
    let (mut no_trades, mut unpriced) = (false, false);
    for reward in rewards.iter().filter(offered) {
        match reward.item.map_or(Sold::NotTraded, &sold) {
            Sold::For {
                divines,
                few_trades,
            } => {
                let whole = divines * f64::from(reward.count);
                let (low, high, few) = price.unwrap_or((whole, whole, false));
                price = Some((low.min(whole), high.max(whole), few || few_trades));
            }
            Sold::NoTrades => (no_trades, unpriced) = (true, true),
            Sold::NotTraded => unpriced = true,
        }
    }
    match price {
        Some((low, high, few_trades)) => Worth::Price {
            low,
            high,
            few_trades,
            or_unpriced: unpriced,
        },
        None if no_trades => Worth::NoTrades,
        None => Worth::NotTraded,
    }
}

/// What a plate says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlateWords {
    /// The price, and the currency it's in.
    pub price: Option<(String, PriceUnit)>,
    pub note: Option<String>,
    pub best: bool,
}

/// What the plate of `row` says at `market`'s rates.
pub fn plate_words(row: &PricedRow, market: &Market) -> PlateWords {
    let (price, few_trades, or_unpriced) = match row.worth {
        Worth::Price {
            low,
            high,
            few_trades,
            or_unpriced,
        } => {
            let (amount, unit) = market.in_display_unit(low);
            // Both ends in the unit of the cheaper.
            let (from, to) = (glance(amount), glance(amount * (high / low)));
            let amount = if from == to {
                from
            } else {
                format!("{from}–{to}")
            };
            (Some((amount, unit)), few_trades, or_unpriced)
        }
        Worth::NoTrades => {
            return PlateWords {
                price: None,
                note: Some(tr!("no trades").to_owned()),
                best: false,
            };
        }
        Worth::NotTraded => {
            return PlateWords {
                price: None,
                note: Some(tr!("not on the exchange").to_owned()),
                best: false,
            };
        }
    };
    let notes: Vec<&str> = [
        row.best.then(|| tr!("best")),
        few_trades.then(|| tr!("few trades")),
        or_unpriced.then(|| tr!("or no trades")),
    ]
    .into_iter()
    .flatten()
    .collect();
    PlateWords {
        price,
        note: (!notes.is_empty()).then(|| notes.join(" · ")),
        best: row.best,
    }
}

/// `amount` as a plate says it, to be read at a glance beside seven others: whole from ten up,
/// to a tenth from one up -- `48`, `2,5`, `0,15` -- where the panel's prices say more
/// (`i18n::number`).
fn glance(amount: f64) -> String {
    i18n::number(if amount >= 10.0 {
        amount.round()
    } else if amount >= 1.0 {
        (amount * 10.0).round() / 10.0
    } else {
        amount
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_book::{self, BookRow};

    /// The rows of the built-in table's combinations giving `names`, 95 pixels apart.
    fn rows(names: &[&str]) -> Vec<BookRow> {
        let book = rune_book::book();
        let giving = |name: &str| {
            (0..)
                .map_while(|index| Some((index, book.combination(index)?)))
                .find(|(_, known)| known.rewards.iter().any(|reward| reward.name == name))
                .unwrap_or_else(|| panic!("no combination gives {name}"))
                .0
        };
        names
            .iter()
            .enumerate()
            .map(|(index, name)| BookRow {
                combination: giving(name),
                middle: 300 + 95 * index as i32,
            })
            .collect()
    }

    fn sells(divines: f64) -> Sold {
        Sold::For {
            divines,
            few_trades: false,
        }
    }

    fn exactly(divines: f64) -> Worth {
        Worth::Price {
            low: divines,
            high: divines,
            few_trades: false,
            or_unpriced: false,
        }
    }

    #[test]
    fn a_row_is_worth_its_whole_reward_and_the_dearest_is_best() {
        let rows = rows(&["Void Flux", "Chaos Orb", "Unique Jewellery", "Regal Orb"]);
        let priced = price_rows(&rows, rune_book::book(), Some(80), |id| match id {
            "Metadata/Items/Currency/CurrencyArcaneFluxChaos" => sells(0.25),
            "Metadata/Items/Currency/CurrencyRerollRare" => sells(0.125),
            _ => Sold::NoTrades,
        });
        let chaos = rune_book::book().combination(rows[1].combination).unwrap();
        let count = f64::from(chaos.rewards[0].count);
        assert!(count > 2.0, "{chaos:?}");
        let worths: Vec<(Worth, bool)> = priced.iter().map(|row| (row.worth, row.best)).collect();
        assert_eq!(
            worths,
            [
                (exactly(0.25), false),
                (exactly(0.125 * count), true),
                (Worth::NotTraded, false),
                (Worth::NoTrades, false),
            ]
        );
        assert_eq!(priced[2].middle, rows[2].middle);
    }

    #[test]
    fn a_lone_price_is_not_the_best_of_anything() {
        let rows = rows(&["Void Flux", "Unique Jewellery"]);
        let priced = price_rows(&rows, rune_book::book(), None, |_| sells(1.0));
        assert!(priced.iter().all(|row| !row.best), "{priced:?}");
    }

    #[test]
    fn a_flux_is_the_one_of_the_areas_level() {
        let book = rune_book::book();
        let rows = rows(&["Thaumaturgic Flux (Level 18)"]);
        let levels = |id: &str| -> f64 {
            let flux = &book.combination(rows[0].combination).unwrap().rewards;
            let of = flux.iter().find(|flux| flux.item == Some(id)).unwrap();
            f64::from(of.levels.0)
        };
        let at = |area_level| price_rows(&rows, book, area_level, |id| sells(levels(id)))[0].worth;
        // The level 18 flux is offered from area level 77 on, the level 5 one from 13.
        assert_eq!(at(Some(82)), exactly(77.0));
        assert_eq!(at(Some(14)), exactly(13.0));
        assert_eq!(
            at(None),
            Worth::Price {
                low: 13.0,
                high: 77.0,
                few_trades: false,
                or_unpriced: false,
            }
        );
    }

    #[test]
    fn runes_that_make_either_of_two_things_say_what_both_sell_for() {
        let rows = rows(&["Mind Rune", "Void Flux"]);
        let priced = price_rows(&rows, rune_book::book(), Some(80), |id| {
            let ward = id.contains("Ward");
            Sold::For {
                divines: if ward { 0.5 } else { 0.25 },
                few_trades: ward,
            }
        });
        assert_eq!(
            priced[0].worth,
            Worth::Price {
                low: 0.25,
                high: 0.5,
                few_trades: true,
                or_unpriced: false,
            }
        );
        // Worth 0.25 for sure, as much as the flux: the first of equals.
        assert!(priced[0].best);
    }

    #[test]
    fn a_row_that_may_be_a_thing_without_a_price_is_not_called_the_best() {
        let rows = rows(&["Mind Rune", "Void Flux", "Chaos Orb"]);
        let priced = price_rows(&rows, rune_book::book(), Some(80), |id| {
            match id.rsplit('/').next().unwrap() {
                "CurrencyArcaneFluxChaos" => sells(0.25),
                "CurrencyRerollRare" => sells(0.001),
                rune if rune.contains("Ward") => Sold::NoTrades,
                _ => sells(0.5),
            }
        });
        assert_eq!(
            priced[0].worth,
            Worth::Price {
                low: 0.5,
                high: 0.5,
                few_trades: false,
                or_unpriced: true,
            }
        );
        let best: Vec<bool> = priced.iter().map(|row| row.best).collect();
        assert_eq!(best, [false, true, false]);
    }

    #[test]
    fn a_plate_rounds_to_what_a_glance_takes_in() {
        for (amount, words) in [
            (290.4, "290"),
            (48.23, "48"),
            (9.96, "10"),
            (2.54, "2.5"),
            (1.0, "1"),
            (0.153, "0.15"),
        ] {
            assert_eq!(glance(amount).replace(',', "."), words, "{amount}");
        }
    }
}
