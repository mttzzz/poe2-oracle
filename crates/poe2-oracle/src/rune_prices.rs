//! What the plates beside the rows of the game's Runeshape Combinations book say
//! (`ui::remnant_prices` shows them): what each row's reward sells for, on the Currency Exchange
//! or, a skill gem, on the trade site; which of the rows is worth most; and which prices are rough.
//!
//! A row is known by its runes (`rune_book`), and a few sets of them make more than one thing:
//!
//! - fourteen levels of the Thaumaturgic Flux, one for each span of area levels: the area's level
//!   says which, as the game's log has it (`xp_tracker::entered_area_level`);
//! - two different runes: the book has a row for each, alike but for the name, which isn't read.
//!   Both rows then say what the two sell for, from the cheaper to the dearer.
//!
//! Pure, so it's tested on every target.

use oracle_protocol::GemPrice;
use trade_client::cx::{self, Market};
use trade_client::rates::PriceUnit;

use crate::i18n;
use crate::rune_book::{BookRow, Reward, RuneBook, Seen};

/// What one of an item sells for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sold {
    pub divines: f64,
    /// Few traded it, or it's what sellers ask rather than what was paid.
    pub rough: bool,
}

/// What `reward` sells for apiece, if anything tells: a skill gem what `gems` has it listed for,
/// anything else what `market` has it traded for.
pub fn sold(reward: &Reward, market: &Market, gems: &[GemPrice]) -> Option<Sold> {
    match reward.gem {
        Some(level) => listed(reward.name, level, gems, |currency| {
            market.value_in_divines(currency)
        }),
        None => traded(reward.item?, market),
    }
    .filter(|sold| sold.divines > 0.0)
}

/// GGG's record of the exchange's last hours prices the item with metadata id `metadata_id`, else
/// poe2scout (`Market::value_in_divines`) -- which for an item the record doesn't have is a price
/// from longer ago, so told by few trades; with the record out of reach altogether, nothing says
/// how few.
fn traded(metadata_id: &str, market: &Market) -> Option<Sold> {
    let trade_id = cx::trade_id(metadata_id)?;
    Some(Sold {
        divines: market.value_in_divines(trade_id)?,
        rough: match market.price(trade_id) {
            Some(price) => price.units < cx::LIQUID_MIN,
            None => market.hours.is_some(),
        },
    })
}

/// The gem `name` of level `level` for what `gems` has it listed for, one of a currency being
/// worth what `in_divines` says.
fn listed(
    name: &str,
    level: u32,
    gems: &[GemPrice],
    in_divines: impl Fn(&str) -> Option<f64>,
) -> Option<Sold> {
    let gem = gems
        .iter()
        .find(|gem| gem.level == level && gem.name == name)?;
    let asked = gem.price.as_ref()?;
    Some(Sold {
        divines: asked.amount * in_divines(&asked.currency)?,
        rough: true,
    })
}

/// What a row's whole reward is worth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Worth {
    /// In divines, from `low` to `high`: the same but for a row that may be one of two things.
    Price {
        low: f64,
        high: f64,
        rough: bool,
        /// One of the things it may be has no price: it may be worth anything.
        or_unpriced: bool,
    },
    /// Nothing tells: nobody sold it lately.
    Unpriced,
    /// It isn't one item -- any unique of a class, say -- so there is no telling.
    Random,
}

/// A row of the open book, priced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PricedRow {
    /// `BookRow::middle`.
    pub middle: i32,
    /// Whether something covers it, so that it takes no plate (`Seen::Nothing`).
    pub covered: bool,
    pub worth: Worth,
    /// The dearest of the book's rows on screen, those covered too -- of at least two that have a
    /// price.
    pub best: bool,
}

/// `rows`, those on screen, with what each is worth, one of each reward going for what `sold` says,
/// in an area of level `area_level` if that's known.
pub fn price_rows<'a>(
    rows: impl IntoIterator<Item = &'a BookRow>,
    book: &RuneBook,
    area_level: Option<u32>,
    sold: impl Fn(&Reward) -> Option<Sold>,
) -> Vec<PricedRow> {
    let mut priced: Vec<PricedRow> = rows
        .into_iter()
        .filter_map(|row| {
            let combination = book.combination(row.combination)?;
            Some(PricedRow {
                middle: row.middle,
                covered: row.seen == Seen::Nothing,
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

fn worth(
    rewards: &[Reward],
    area_level: Option<u32>,
    sold: impl Fn(&Reward) -> Option<Sold>,
) -> Worth {
    let offered = |reward: &&Reward| {
        area_level.is_none_or(|level| (reward.levels.0..=reward.levels.1).contains(&level))
    };
    let mut price: Option<(f64, f64, bool)> = None;
    let (mut unpriced, mut random) = (false, false);
    for reward in rewards.iter().filter(offered) {
        match sold(reward) {
            Some(Sold { divines, rough }) => {
                let whole = divines * f64::from(reward.count);
                let (low, high, any_rough) = price.unwrap_or((whole, whole, false));
                price = Some((low.min(whole), high.max(whole), any_rough || rough));
            }
            None if reward.item.is_none() => random = true,
            None => unpriced = true,
        }
    }
    match price {
        Some((low, high, rough)) => Worth::Price {
            low,
            high,
            rough,
            or_unpriced: unpriced || random,
        },
        None if random => Worth::Random,
        None => Worth::Unpriced,
    }
}

/// What a plate says: a price and its currency, or a sign alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlateWords {
    pub text: String,
    pub unit: Option<PriceUnit>,
    pub tone: Tone,
}

/// How a plate looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Best,
    Plain,
    /// A rough price, or none.
    Faint,
}

impl PlateWords {
    /// Of a row nothing tells the price of.
    pub fn unpriced() -> PlateWords {
        PlateWords {
            text: "—".to_owned(),
            unit: None,
            tone: Tone::Faint,
        }
    }
}

/// What the plate of `row` says, `in_unit` telling the unit an amount of divines reads best in
/// (`Market::in_display_unit`).
pub fn plate_words(row: &PricedRow, in_unit: impl Fn(f64) -> (f64, PriceUnit)) -> PlateWords {
    match row.worth {
        Worth::Price {
            low,
            high,
            rough,
            or_unpriced,
        } => {
            let (amount, unit) = in_unit(low);
            // Both ends in the unit of the cheaper.
            let (from, to) = (glance(amount), glance(amount * (high / low)));
            // `<0,01` is as rough as can be.
            let sign = if rough && !from.starts_with('<') {
                "≈"
            } else {
                ""
            };
            let mut text = format!("{sign}{from}");
            if or_unpriced {
                text += "–?";
            } else if from != to {
                text.push('–');
                text += &to;
            }
            PlateWords {
                text,
                unit: Some(unit),
                tone: match (row.best, rough) {
                    (true, _) => Tone::Best,
                    (false, false) => Tone::Plain,
                    (false, true) => Tone::Faint,
                },
            }
        }
        Worth::Unpriced => PlateWords::unpriced(),
        Worth::Random => PlateWords {
            text: "?".to_owned(),
            ..PlateWords::unpriced()
        },
    }
}

/// `amount` as a plate says it, to be read at a glance beside seven others: whole from ten up, to a
/// tenth from a tenth up, to a hundredth below -- `48`, `2,5`, `0,3`, `0,04` -- where the panel's
/// prices say more (`i18n::number`). What's worth less than a hundredth is `<0,01`.
fn glance(amount: f64) -> String {
    let rounded = |places: f64| i18n::number((amount * places).round() / places);
    if amount >= 10.0 {
        rounded(1.0)
    } else if amount >= 0.1 {
        rounded(10.0)
    } else if amount >= 0.01 {
        rounded(100.0)
    } else {
        format!("<{}", i18n::number(0.01))
    }
}

#[cfg(test)]
mod tests {
    use oracle_protocol::AskingPrice;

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
                seen: Seen::Whole,
            })
            .collect()
    }

    fn sells(divines: f64) -> Option<Sold> {
        Some(Sold {
            divines,
            rough: false,
        })
    }

    fn exactly(divines: f64) -> Worth {
        Worth::Price {
            low: divines,
            high: divines,
            rough: false,
            or_unpriced: false,
        }
    }

    #[test]
    fn a_row_is_worth_its_whole_reward_and_the_dearest_is_best() {
        let rows = rows(&["Void Flux", "Chaos Orb", "Unique Jewellery", "Regal Orb"]);
        let priced = price_rows(&rows, rune_book::book(), Some(80), |reward| {
            match reward.name {
                "Void Flux" => sells(0.25),
                "Chaos Orb" => sells(0.125),
                _ => None,
            }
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
                (Worth::Random, false),
                (Worth::Unpriced, false),
            ]
        );
        assert_eq!(priced[2].middle, rows[2].middle);
    }

    #[test]
    fn a_covered_row_is_still_the_best() {
        let mut rows = rows(&["Void Flux", "Chaos Orb", "Regal Orb"]);
        rows[1].seen = Seen::Nothing;
        rows[2].seen = Seen::Start;
        let priced = price_rows(&rows, rune_book::book(), Some(80), |reward| {
            sells(if reward.name == "Chaos Orb" { 1.0 } else { 0.1 })
        });
        let told: Vec<(bool, bool)> = priced.iter().map(|row| (row.covered, row.best)).collect();
        assert_eq!(told, [(false, false), (true, true), (false, false)]);
    }

    #[test]
    fn a_lone_price_is_not_the_best_of_anything() {
        let rows = rows(&["Void Flux", "Unique Jewellery"]);
        let priced = price_rows(&rows, rune_book::book(), None, |reward| {
            reward.item.and_then(|_| sells(1.0))
        });
        assert!(priced.iter().all(|row| !row.best), "{priced:?}");
    }

    #[test]
    fn a_flux_is_the_one_of_the_areas_level() {
        let book = rune_book::book();
        let rows = rows(&["Thaumaturgic Flux (Level 18)"]);
        let at = |area_level| {
            let from_level = |flux: &Reward| sells(f64::from(flux.levels.0));
            price_rows(&rows, book, area_level, from_level)[0].worth
        };
        // The level 18 flux is offered from area level 77 on, the level 5 one from 13.
        assert_eq!(at(Some(82)), exactly(77.0));
        assert_eq!(at(Some(14)), exactly(13.0));
        assert_eq!(
            at(None),
            Worth::Price {
                low: 13.0,
                high: 77.0,
                rough: false,
                or_unpriced: false,
            }
        );
    }

    #[test]
    fn runes_that_make_either_of_two_things_say_what_both_sell_for() {
        let rows = rows(&["Mind Rune", "Void Flux"]);
        let priced = price_rows(&rows, rune_book::book(), Some(80), |reward| {
            let ward = reward.name == "Ward Rune";
            Some(Sold {
                divines: if ward { 0.5 } else { 0.25 },
                rough: ward,
            })
        });
        assert_eq!(
            priced[0].worth,
            Worth::Price {
                low: 0.25,
                high: 0.5,
                rough: true,
                or_unpriced: false,
            }
        );
        // Worth 0.25 for sure, as much as the flux: the first of equals.
        assert!(priced[0].best);
    }

    #[test]
    fn a_row_that_may_be_a_thing_without_a_price_is_not_called_the_best() {
        let rows = rows(&["Mind Rune", "Void Flux", "Chaos Orb"]);
        let priced = price_rows(&rows, rune_book::book(), Some(80), |reward| {
            match reward.name {
                "Void Flux" => sells(0.25),
                "Chaos Orb" => sells(0.001),
                "Ward Rune" => None,
                _ => sells(0.5),
            }
        });
        assert_eq!(
            priced[0].worth,
            Worth::Price {
                low: 0.5,
                high: 0.5,
                rough: false,
                or_unpriced: true,
            }
        );
        let best: Vec<bool> = priced.iter().map(|row| row.best).collect();
        assert_eq!(best, [false, true, false]);
    }

    #[test]
    fn a_gem_sells_for_what_its_level_is_listed_for() {
        let gem = |level, price: Option<(f64, &str)>| GemPrice {
            name: "Skyfall".to_owned(),
            level,
            listed: 9,
            price: price.map(|(amount, currency)| AskingPrice {
                amount,
                currency: currency.to_owned(),
            }),
        };
        let gems = [
            gem(0, Some((30.0, "exalted"))),
            gem(20, Some((2.0, "chaos"))),
        ];
        let in_divines = |currency: &str| match currency {
            "exalted" => Some(0.005),
            "chaos" => Some(0.05),
            _ => None,
        };
        let sold = |level, gems: &[GemPrice]| listed("Skyfall", level, gems, in_divines);
        let rough = |divines| {
            Some(Sold {
                divines,
                rough: true,
            })
        };
        assert_eq!(sold(0, &gems), rough(0.15));
        assert_eq!(sold(20, &gems), rough(0.1));
        // Not gathered yet, nobody sells it, or for something nothing prices.
        assert_eq!(sold(0, &[]), None);
        assert_eq!(sold(0, &[gem(0, None)]), None);
        assert_eq!(sold(0, &[gem(0, Some((1.0, "mirror")))]), None);
    }

    #[test]
    fn a_plate_says_a_price_and_how_far_it_goes() {
        use PriceUnit::{Divine, Exalted};
        let price = |low, high, rough, or_unpriced| Worth::Price {
            low,
            high,
            rough,
            or_unpriced,
        };
        let sure = price(0.1, 0.1, false, false);
        for (worth, best, words, unit, tone) in [
            (sure, false, "20", Some(Exalted), Tone::Plain),
            (sure, true, "20", Some(Exalted), Tone::Best),
            (exactly(2.54), false, "2.5", Some(Divine), Tone::Plain),
            (
                price(0.004, 0.004, true, false),
                false,
                "≈0.8",
                Some(Exalted),
                Tone::Faint,
            ),
            (
                price(0.1, 0.1, true, false),
                true,
                "≈20",
                Some(Exalted),
                Tone::Best,
            ),
            (
                price(0.004, 0.0125, false, false),
                false,
                "0.8–2.5",
                Some(Exalted),
                Tone::Plain,
            ),
            (
                price(0.000_01, 0.000_01, true, false),
                false,
                "<0.01",
                Some(Exalted),
                Tone::Faint,
            ),
            // The two round to the same.
            (
                price(0.1, 0.101, false, false),
                false,
                "20",
                Some(Exalted),
                Tone::Plain,
            ),
            (
                price(0.004, 0.004, false, true),
                false,
                "0.8–?",
                Some(Exalted),
                Tone::Plain,
            ),
            (Worth::Unpriced, false, "—", None, Tone::Faint),
            (Worth::Random, false, "?", None, Tone::Faint),
        ] {
            let row = PricedRow {
                covered: false,
                middle: 0,
                worth,
                best,
            };
            // 200 exalted to the divine.
            let said = plate_words(&row, |divines| {
                if divines < 1.0 {
                    (divines * 200.0, Exalted)
                } else {
                    (divines, Divine)
                }
            });
            let text = said.text.replace(',', ".");
            assert_eq!((text.as_str(), said.unit, said.tone), (words, unit, tone));
        }
    }

    #[test]
    fn a_plate_rounds_to_what_a_glance_takes_in() {
        for (amount, words) in [
            (290.4, "290"),
            (48.23, "48"),
            (9.96, "10"),
            (2.54, "2.5"),
            (1.0, "1"),
            (0.283, "0.3"),
            (0.0123, "0.01"),
            (0.0041, "<0.01"),
        ] {
            assert_eq!(glance(amount).replace(',', "."), words, "{amount}");
        }
    }
}
