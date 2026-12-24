//! What the plates beside the rows of the game's Runeshape Combinations book say
//! (`ui::remnant_prices` shows them): what each row's reward sells for on the Currency Exchange,
//! which of the rows is worth most, and what's to be known about a price.
//!
//! A row is known by its runes (`rune_book`), and a few sets of them make more than one thing:
//!
//! - fourteen levels of the Thaumaturgic Flux, one for each span of area levels: the area's level
//!   says which, as the game's log has it (`xp_tracker::entered_area_level`);
//! - two different runes: the book has a row for each, alike but for the name, which isn't read.
//!   Both rows then say what the two sell for, from the cheaper to the dearer.
//!
//! Pure, so it's tested on every target.

use trade_client::cx::{self, Market};
use trade_client::rates::PriceUnit;

use crate::i18n;
use crate::rune_book::{BookRows, Reward, RuneBook};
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

/// `rows` with what each is worth, one of each item going for what `sold` says of its metadata
/// id, in an area of level `area_level` if that's known.
pub fn price_rows(
    rows: &BookRows,
    book: &RuneBook,
    area_level: Option<u32>,
    sold: impl Fn(&str) -> Sold,
) -> Vec<PricedRow> {
    let mut priced: Vec<PricedRow> = rows
        .rows
        .iter()
        .filter_map(|row| {
            let combination = book.combination(row.combination)?;
            Some(PricedRow {
                middle: row.middle,
                worth: worth(&combination.rewards, area_level, &sold),
                best: false,
            })
        })
        .collect();
    // A row that may be one of two things counts as the cheaper: that much it's worth for sure.
    let values: Vec<(usize, f64)> = priced
        .iter()
        .enumerate()
        .filter_map(|(index, row)| match row.worth {
            Worth::Price { low, .. } => Some((index, low)),
            Worth::NoTrades | Worth::NotTraded => None,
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
    let mut worth = Worth::NotTraded;
    for reward in rewards.iter().filter(offered) {
        let one = reward.item.map_or(Sold::NotTraded, &sold);
        worth = match (worth, one) {
            (
                Worth::Price {
                    low,
                    high,
                    few_trades,
                },
                Sold::For {
                    divines,
                    few_trades: few,
                },
            ) => {
                let whole = divines * f64::from(reward.count);
                Worth::Price {
                    low: low.min(whole),
                    high: high.max(whole),
                    few_trades: few_trades || few,
                }
            }
            (
                _,
                Sold::For {
                    divines,
                    few_trades,
                },
            ) => {
                let whole = divines * f64::from(reward.count);
                Worth::Price {
                    low: whole,
                    high: whole,
                    few_trades,
                }
            }
            (Worth::NotTraded, Sold::NoTrades) => Worth::NoTrades,
            (known, _) => known,
        };
    }
    worth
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
    let (price, few_trades) = match row.worth {
        Worth::Price {
            low,
            high,
            few_trades,
        } => {
            let (amount, unit) = market.in_display_unit(low);
            // Both ends in the unit of the cheaper.
            let (from, to) = (glance(amount), glance(amount * (high / low)));
            let amount = if from == to {
                from
            } else {
                format!("{from}–{to}")
            };
            (Some((amount, unit)), few_trades)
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
    fn rows(names: &[&str]) -> BookRows {
        let book = rune_book::book();
        let giving = |name: &str| {
            (0..)
                .map_while(|index| Some((index, book.combination(index)?)))
                .find(|(_, known)| known.rewards.iter().any(|reward| reward.name == name))
                .unwrap_or_else(|| panic!("no combination gives {name}"))
                .0
        };
        BookRows {
            rows: names
                .iter()
                .enumerate()
                .map(|(index, name)| BookRow {
                    combination: giving(name),
                    middle: 300 + 95 * index as i32,
                })
                .collect(),
            unknown: Vec::new(),
        }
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
        let chaos = rune_book::book()
            .combination(rows.rows[1].combination)
            .unwrap();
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
        assert_eq!(priced[2].middle, rows.rows[2].middle);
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
            let flux = &book.combination(rows.rows[0].combination).unwrap().rewards;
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
                few_trades: false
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
                few_trades: true
            }
        );
        // Worth 0.25 for sure, as much as the flux: the first of equals.
        assert!(priced[0].best);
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
