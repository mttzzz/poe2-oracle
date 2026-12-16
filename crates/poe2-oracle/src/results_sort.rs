//! How the price panel's results table is ordered: by what each price is worth at the Currency
//! Exchange's rates, or by the column header the player clicked -- and when the first page of
//! listings says cheaper ones may be further down. Pure, so the native test pass covers it;
//! `price_check` applies it to its rows and `ui::panel::results` draws the headers and the note.
//!
//! The trade site sorts a search by price across currencies at rates it doesn't publish, and they
//! disagree with the exchange's: in Forbidden Rites (2026-11-29) it counted 1 Vaal Orb as 1.25 to
//! 1.67 Exalted Orbs, where GGG's record of the exchange had it near 7, so a page listed 3 vaal,
//! then 5 exalted, then 4 vaal. The table sorts what the site gave by the exchange's rates: a row's
//! worth in divines is its amount times `Market::value_in_divines` of its currency, the very number
//! `render_price`'s "≈" shows.
//!
//! The same rates keep listings that are cheap by the exchange's off the page. The site gives a
//! page up to a price bound of its own, and a listing in exalted or divine priced above the dearest
//! one on the page lies beyond it, however little it is worth next to the page's rows in other
//! currencies. Live, a page of 5 exalted and then nine listings of 4 vaal (about 29.7 exalted each
//! by the market) was in the market's order, and a search for exalted and divine alone found 5, 20,
//! 20, 25 and 28 exalted: four listings worth less than all nine, none of them on the page. An
//! Inscribed Ultimatum's first 30 listings were 1 alch and 4 to 5 vaal (29 to 36 exalted), not one
//! in exalted. So the dearest exalted or divine listing on the page is the bound it shows for those
//! two; where the page's rows in other currencies are worth more than it -- or it has none in
//! exalted or divine, and they are worth more than one exalted orb -- cheaper listings in those
//! currencies may lie beyond ([`cheaper_may_be_further_down`]). The panel says so under "Found:"
//! and sends nothing about it: the player can search those currencies alone by choosing Exalted or
//! Divine in the price currency beside Search.

use std::cmp::Ordering;

use trade_client::{FetchedItem, PriceCurrency};

use crate::relative_time;

/// A column of the results table the player can sort by -- not the seller's, whose names say
/// nothing to order by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Price,
    ItemLevel,
    Listed,
}

impl SortColumn {
    /// The direction a first click on the column's header sorts in: the cheapest, the highest and
    /// the newest first.
    pub fn first_direction(self) -> SortDirection {
        match self {
            SortColumn::Price => SortDirection::Ascending,
            SortColumn::ItemLevel | SortColumn::Listed => SortDirection::Descending,
        }
    }
}

/// Which way a sort runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    /// From the lowest value: the cheapest, the lowest item level, the oldest.
    Ascending,
    /// From the highest value.
    Descending,
}

impl SortDirection {
    fn reversed(self) -> SortDirection {
        match self {
            SortDirection::Ascending => SortDirection::Descending,
            SortDirection::Descending => SortDirection::Ascending,
        }
    }

    /// The arrow a header shows for it: ▲ up the values, ▼ down them.
    pub fn arrow(self) -> &'static str {
        match self {
            SortDirection::Ascending => "▲",
            SortDirection::Descending => "▼",
        }
    }
}

/// How the table is sorted: by which column, and which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultsSort {
    pub column: SortColumn,
    pub direction: SortDirection,
}

impl Default for ResultsSort {
    /// By price, the cheapest first: where every price check starts.
    fn default() -> Self {
        ResultsSort {
            column: SortColumn::Price,
            direction: SortColumn::Price.first_direction(),
        }
    }
}

impl ResultsSort {
    /// The sort a click on `column`'s header makes: the column's own first direction, or -- on the
    /// column the table is sorted by already -- the other way.
    pub fn clicked(self, column: SortColumn) -> ResultsSort {
        let direction = if self.column == column {
            self.direction.reversed()
        } else {
            column.first_direction()
        };
        ResultsSort { column, direction }
    }

    /// The arrow `column`'s header shows: the direction's, on the column sorted by; none on the
    /// others.
    pub fn arrow(self, column: SortColumn) -> Option<&'static str> {
        (self.column == column).then(|| self.direction.arrow())
    }
}

/// What the table sorts a listing by: the three parts of it the columns show, borrowed.
#[derive(Debug, Clone, Copy)]
pub struct RowKeys<'a> {
    /// The listing's price -- the amount and its currency's trade id -- when it has one.
    pub price: Option<(f64, &'a str)>,
    /// The item's level, `None` for the kinds of item that have none.
    pub item_level: Option<u32>,
    /// When the trade site indexed the listing: its ISO-8601 timestamp, as the API gives it.
    pub indexed: &'a str,
}

impl<'a> RowKeys<'a> {
    /// A fetched listing's.
    pub fn of(listing: &'a FetchedItem) -> RowKeys<'a> {
        RowKeys {
            price: listing
                .price
                .as_ref()
                .map(|(amount, currency)| (*amount, currency.as_str())),
            item_level: listing.item.item_level,
            indexed: &listing.indexed,
        }
    }

    /// The number `column` sorts the listing by, `None` where there is none to sort by: a price in
    /// a currency the market has no value for, an item level the item doesn't have -- gems and
    /// currency list 0 -- or a time the API didn't write as it does.
    fn value(
        &self,
        column: SortColumn,
        value_in_divines: &impl Fn(&str) -> Option<f64>,
    ) -> Option<f64> {
        match column {
            SortColumn::Price => {
                let (amount, currency) = self.price?;
                Some(amount * value_in_divines(currency)?)
            }
            SortColumn::ItemLevel => self.item_level.filter(|&level| level > 0).map(f64::from),
            SortColumn::Listed => {
                relative_time::parse_utc(self.indexed).map(|seconds| seconds as f64)
            }
        }
    }
}

/// The order the table shows `rows` in, as their places in `rows` from the top: sorted as `sort`
/// says, where a listing with no value to sort by comes after every one with -- in either
/// direction -- and listings of equal value stay in the order the trade site gave them.
/// `value_in_divines` is a currency's worth in divines (`Market::value_in_divines`): `None` for
/// one the market has no price for, and for every currency while no market is loaded, when the
/// price sort leaves the site's order as it is.
pub fn display_order(
    rows: &[RowKeys<'_>],
    sort: ResultsSort,
    value_in_divines: impl Fn(&str) -> Option<f64>,
) -> Vec<usize> {
    let values: Vec<Option<f64>> = rows
        .iter()
        .map(|row| row.value(sort.column, &value_in_divines))
        .collect();
    let mut order: Vec<usize> = (0..rows.len()).collect();
    // A stable sort: places the values tie in stay in the site's order.
    order.sort_by(|&a, &b| compare(values[a], values[b], sort.direction));
    order
}

/// `a` against `b` in `direction`, a missing value after every present one.
fn compare(a: Option<f64>, b: Option<f64>, direction: SortDirection) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => match direction {
            SortDirection::Ascending => a.total_cmp(&b),
            SortDirection::Descending => b.total_cmp(&a),
        },
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// The two currencies a cheap listing is priced in.
const EXALTED: &str = "exalted";
const DIVINE: &str = "divine";

/// Whether `currency` (a trade id) is exalted or divine.
fn is_exalted_or_divine(currency: &str) -> bool {
    matches!(currency, EXALTED | DIVINE)
}

/// What a page has priced in one kind of currency: exalted or divine, or any other.
#[derive(Default)]
struct PricedIn {
    /// Whether the page has a listing priced so.
    any: bool,
    /// The most one is worth at the exchange's rates, in divines: `None` for a page with none
    /// priced so, and for one with none in a currency the market has a price for.
    dearest: Option<f64>,
}

impl PricedIn {
    /// Takes in a listing worth `worth` divines, `None` where the market has no price for its
    /// currency.
    fn take(&mut self, worth: Option<f64>) {
        self.any = true;
        self.dearest = match (self.dearest, worth) {
            (Some(dearest), Some(worth)) => Some(dearest.max(worth)),
            (dearest, worth) => dearest.or(worth),
        };
    }
}

/// Whether a search whose first page is `page` gives reason to think that cheaper listings in
/// exalted or divine lie beyond the price bound the site gave it -- the note under "Found:" says
/// so. All of these hold:
/// - `price`, the player's price currency, is [`PriceCurrency::Any`]: any other choice narrows the
///   search as the player wants already. An exact search has no price filter, so it counts as
///   `Any`;
/// - the page has a price in a currency other than exalted or divine, worth something by the
///   exchange's rates;
/// - and either
///   - the page has no price in exalted or divine at all: the cheapest listing those currencies
///     can show is one Exalted Orb, so the page gives reason only when a row in another currency
///     is worth more than that -- a page of cheap alchemy listings is below it;
///   - or the dearest of the page's rows in other currencies is worth more than the dearest in
///     exalted or divine, both by the exchange's rates (`value_in_divines`, which prices exalted
///     and divine too): a listing in exalted or divine priced between the two is beyond the bound
///     and worth less than that row. A row in a currency the market has no price for can't be
///     compared and counts for nothing here, and with no market loaded `value_in_divines` knows no
///     currency at all: the page says nothing then.
pub fn cheaper_may_be_further_down(
    price: PriceCurrency,
    page: &[RowKeys<'_>],
    value_in_divines: impl Fn(&str) -> Option<f64>,
) -> bool {
    if price != PriceCurrency::Any {
        return false;
    }
    let (mut cheap, mut other) = (PricedIn::default(), PricedIn::default());
    for (amount, currency) in page.iter().filter_map(|row| row.price) {
        let priced = if is_exalted_or_divine(currency) {
            &mut cheap
        } else {
            &mut other
        };
        priced.take(value_in_divines(currency).map(|divines| amount * divines));
    }
    match (cheap.dearest, other.dearest) {
        (Some(cheap), Some(other)) => other > cheap,
        (None, Some(other)) => value_in_divines(EXALTED).is_some_and(|exalted| other > exalted),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use trade_client::{AccountStatus, ListedItem};

    use super::*;

    /// A listing with a price and nothing else the sort reads.
    fn listing(id: &str, amount: f64, currency: &str) -> FetchedItem {
        FetchedItem {
            id: id.to_owned(),
            item: ListedItem::default(),
            price: Some((amount, currency.to_owned())),
            account_name: String::new(),
            indexed: String::new(),
            account_status: AccountStatus::Online,
            instant_buyout: false,
            in_demand: false,
            gone: false,
            whisper: None,
            whisper_token: None,
            hideout_token: None,
        }
    }

    /// A listing of item level `level`, listed `indexed`.
    fn level_listing(id: &str, level: Option<u32>, indexed: &str) -> FetchedItem {
        FetchedItem {
            item: ListedItem {
                item_level: level,
                ..ListedItem::default()
            },
            indexed: indexed.to_owned(),
            ..listing(id, 1.0, "exalted")
        }
    }

    /// The market's worth in divines of what the tests trade in: 420 exalted to the divine, a
    /// vaal worth 7.3 exalted -- the rates of Forbidden Rites on 2026-11-29 -- a chaos worth 10, an
    /// alch worth a third of an exalted, and no price for anything else.
    fn market(currency: &str) -> Option<f64> {
        match currency {
            "divine" => Some(1.0),
            "exalted" => Some(1.0 / 420.0),
            "vaal" => Some(7.3 / 420.0),
            "chaos" => Some(10.0 / 420.0),
            "alch" => Some(0.3 / 420.0),
            _ => None,
        }
    }

    fn no_market(_: &str) -> Option<f64> {
        None
    }

    /// The ids of `rows`, in the order `sort` shows them.
    fn shown(
        rows: &[FetchedItem],
        sort: ResultsSort,
        value_in_divines: impl Fn(&str) -> Option<f64>,
    ) -> Vec<&str> {
        let keys: Vec<_> = rows.iter().map(RowKeys::of).collect();
        display_order(&keys, sort, value_in_divines)
            .into_iter()
            .map(|place| rows[place].id.as_str())
            .collect()
    }

    fn by(column: SortColumn, direction: SortDirection) -> ResultsSort {
        ResultsSort { column, direction }
    }

    /// The trade site's page in Forbidden Rites: its order puts 3 vaal before 5 exalted before 4
    /// vaal, and 1 chance -- a currency this market has no price for -- first of all.
    fn site_page() -> Vec<FetchedItem> {
        vec![
            listing("chance", 1.0, "chance"),
            listing("v3", 3.0, "vaal"),
            listing("e5", 5.0, "exalted"),
            listing("v4", 4.0, "vaal"),
            listing("e2a", 2.0, "exalted"),
            listing("e2b", 2.0, "exalted"),
            listing("d1", 1.0, "divine"),
            listing("annul", 9.0, "annul"),
        ]
    }

    #[test]
    fn price_sorts_by_what_it_is_worth_at_the_markets_rates() {
        // 5 exalted (0.012 divine) comes before 3 vaal (0.052) before 4 vaal (0.070), which the
        // site's own order has the other way round; a divine is worth the most of them.
        let page = site_page();
        let up = shown(&page, ResultsSort::default(), market);
        assert_eq!(
            up,
            ["e2a", "e2b", "e5", "v3", "v4", "d1", "chance", "annul"],
            "ascending"
        );
        let down = shown(
            &page,
            by(SortColumn::Price, SortDirection::Descending),
            market,
        );
        assert_eq!(
            down,
            ["d1", "v4", "v3", "e5", "e2a", "e2b", "chance", "annul"],
            "descending"
        );
    }

    #[test]
    fn rows_the_market_has_no_price_for_go_last_in_the_sites_order_in_either_direction() {
        let page = site_page();
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            let order = shown(&page, by(SortColumn::Price, direction), market);
            assert_eq!(
                order[order.len() - 2..],
                ["chance", "annul"],
                "{direction:?}"
            );
        }
    }

    #[test]
    fn rows_of_equal_value_keep_the_sites_order_in_either_direction() {
        // The same price three times: the site's order stands.
        let page = [
            listing("b", 2.0, "exalted"),
            listing("a", 2.0, "exalted"),
            listing("c", 2.0, "exalted"),
        ];
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            assert_eq!(
                shown(&page, by(SortColumn::Price, direction), market),
                ["b", "a", "c"],
                "{direction:?}"
            );
        }
    }

    #[test]
    fn without_a_market_the_sites_order_stands() {
        let page = site_page();
        let order = shown(&page, ResultsSort::default(), no_market);
        let site: Vec<_> = page.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(order, site);
    }

    #[test]
    fn item_level_sorts_highest_first_with_those_having_none_last() {
        let page = [
            level_listing("l80", Some(80), ""),
            level_listing("l82a", Some(82), ""),
            level_listing("none", None, ""),
            level_listing("gem", Some(0), ""),
            level_listing("l82b", Some(82), ""),
        ];
        assert_eq!(
            shown(
                &page,
                by(SortColumn::ItemLevel, SortDirection::Descending),
                market
            ),
            ["l82a", "l82b", "l80", "none", "gem"]
        );
        // Reversed, the ones with none are still last, in the site's order.
        assert_eq!(
            shown(
                &page,
                by(SortColumn::ItemLevel, SortDirection::Ascending),
                market
            ),
            ["l80", "l82a", "l82b", "none", "gem"]
        );
    }

    #[test]
    fn listed_sorts_newest_first_with_an_unreadable_time_last() {
        let page = [
            level_listing("old", Some(1), "2026-11-27T08:00:00Z"),
            level_listing("odd", Some(1), "yesterday"),
            level_listing("new", Some(1), "2026-11-29T10:30:00Z"),
            level_listing("mid", Some(1), "2026-11-28T23:59:59Z"),
        ];
        assert_eq!(
            shown(
                &page,
                by(SortColumn::Listed, SortDirection::Descending),
                market
            ),
            ["new", "mid", "old", "odd"]
        );
        assert_eq!(
            shown(
                &page,
                by(SortColumn::Listed, SortDirection::Ascending),
                market
            ),
            ["old", "mid", "new", "odd"]
        );
    }

    #[test]
    fn a_header_click_sorts_by_its_column_first_way_and_a_second_click_reverses_it() {
        let mut sort = ResultsSort::default();
        assert_eq!(sort, by(SortColumn::Price, SortDirection::Ascending));

        // Another column: its own first way -- the highest and the newest first.
        sort = sort.clicked(SortColumn::ItemLevel);
        assert_eq!(sort, by(SortColumn::ItemLevel, SortDirection::Descending));
        sort = sort.clicked(SortColumn::Listed);
        assert_eq!(sort, by(SortColumn::Listed, SortDirection::Descending));
        // Back to price: cheapest first, not the way price was last left.
        sort = sort.clicked(SortColumn::Price);
        assert_eq!(sort, by(SortColumn::Price, SortDirection::Ascending));

        // The same column again: the other way, and again.
        sort = sort.clicked(SortColumn::Price);
        assert_eq!(sort, by(SortColumn::Price, SortDirection::Descending));
        sort = sort.clicked(SortColumn::Price);
        assert_eq!(sort, by(SortColumn::Price, SortDirection::Ascending));
    }

    #[test]
    fn only_the_sorted_column_shows_an_arrow() {
        let sort = ResultsSort::default();
        assert_eq!(sort.arrow(SortColumn::Price), Some("▲"));
        assert_eq!(sort.arrow(SortColumn::ItemLevel), None);
        assert_eq!(sort.arrow(SortColumn::Listed), None);

        let sort = sort.clicked(SortColumn::Listed);
        assert_eq!(sort.arrow(SortColumn::Listed), Some("▼"));
        assert_eq!(sort.arrow(SortColumn::Price), None);
    }

    /// Whether a search with `price` and a first page of `rows` says cheaper ones may be further
    /// down, by `rates`.
    fn needed(price: PriceCurrency, rows: &[FetchedItem], rates: fn(&str) -> Option<f64>) -> bool {
        let page: Vec<_> = rows.iter().map(RowKeys::of).collect();
        cheaper_may_be_further_down(price, &page, rates)
    }

    /// The rates of the live check of 2026-11-29: a vaal worth 7.425 exalted, so that 4 of them
    /// come to the 29.7 the panel showed; the rest as in `market`.
    fn live_market(currency: &str) -> Option<f64> {
        match currency {
            "vaal" => Some(7.425 / 420.0),
            other => market(other),
        }
    }

    /// Rates of binary fractions, so that what rows are worth compares exactly: a divine is two
    /// chaos, or four exalted.
    fn halves(currency: &str) -> Option<f64> {
        match currency {
            "divine" => Some(1.0),
            "chaos" => Some(0.5),
            "exalted" => Some(0.25),
            _ => None,
        }
    }

    #[test]
    fn a_page_of_exalted_then_dearer_vaal_says_cheaper_ones_may_be_further_down() {
        // The live page of 2026-11-29: 5 exalted, then nine listings of 4 vaal, about 29.7 exalted
        // each by the market. Its order is the market's, yet a search for exalted and divine alone
        // found 5, 20, 20, 25 and 28: four listings worth less than all nine, none on the page.
        let mut page = vec![listing("e5", 5.0, "exalted")];
        page.extend((1..=9).map(|n| listing(&format!("v{n}"), 4.0, "vaal")));
        let site: Vec<_> = page.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(
            shown(&page, ResultsSort::default(), live_market),
            site,
            "in the market's order"
        );
        assert!(needed(PriceCurrency::Any, &page, live_market));
        // With no market loaded there is no worth to set the vaal against, and exalted is on the
        // page: nothing is guessed.
        assert!(!needed(PriceCurrency::Any, &page, no_market), "no market");
    }

    #[test]
    fn a_page_with_nothing_in_exalted_or_divine_says_so_only_when_a_row_is_worth_more_than_one_exalted()
     {
        // The live Inscribed Ultimatum page: 1 alch, then 4 to 5 vaal (29 to 36 exalted), and not
        // one price in exalted: the page shows no bound for those, and a listing of 1 exalted or
        // more could be hidden while worth less than the vaal listings.
        let page = [
            listing("alch", 1.0, "alch"),
            listing("v4a", 4.0, "vaal"),
            listing("v4b", 4.0, "vaal"),
            listing("v5", 5.0, "vaal"),
        ];
        assert!(needed(PriceCurrency::Any, &page, market));
        // With no market loaded there is no worth to compare: nothing is said.
        assert!(!needed(PriceCurrency::Any, &page, no_market), "no market");
        // A page of alchemy listings alone is worth less than the cheapest listing in exalted
        // that could lie beyond it: nothing cheaper is hidden, so nothing is said.
        let cheap = [listing("a1", 1.0, "alch"), listing("a2", 2.0, "alch")];
        assert!(!needed(PriceCurrency::Any, &cheap, market));
        // One vaal orb, worth 7.3 exalted, is past one exalted: said.
        let vaal = [listing("v1", 1.0, "vaal")];
        assert!(needed(PriceCurrency::Any, &vaal, market));
        // A price the market has no value for is no worth to compare, and no price in exalted or
        // divine either.
        let unknown = [listing("chance", 1.0, "chance")];
        assert!(!needed(PriceCurrency::Any, &unknown, market));
    }

    #[test]
    fn the_dearest_listing_in_exalted_or_divine_is_how_far_the_page_reaches() {
        // Two chaos are worth 20 exalted. A page whose exalted listings go up to 30 reaches past
        // them, and what lies beyond is worth 30 or more; one whose go up to 15 doesn't.
        let page = |dearest: f64| {
            [
                listing("c2", 2.0, "chaos"),
                listing("e5", 5.0, "exalted"),
                listing("e", dearest, "exalted"),
            ]
        };
        assert!(!needed(PriceCurrency::Any, &page(30.0), market));
        assert!(needed(PriceCurrency::Any, &page(15.0), market));

        // A divine is worth 420 exalted: the page reaches past every vaal on it, but not 50 chaos.
        let divine = [
            listing("e5", 5.0, "exalted"),
            listing("v3", 3.0, "vaal"),
            listing("v4", 4.0, "vaal"),
            listing("d1", 1.0, "divine"),
        ];
        assert!(!needed(PriceCurrency::Any, &divine, market));
        let more_than_a_divine = [listing("d1", 1.0, "divine"), listing("c50", 50.0, "chaos")];
        assert!(needed(PriceCurrency::Any, &more_than_a_divine, market));
    }

    #[test]
    fn a_row_worth_what_the_dearest_in_exalted_or_divine_is_gives_no_note() {
        // Two chaos are worth a divine at these rates: not more than it, so nothing lies beyond
        // that is worth less; three are.
        let page = |chaos: f64| [listing("d1", 1.0, "divine"), listing("c", chaos, "chaos")];
        assert!(!needed(PriceCurrency::Any, &page(2.0), halves));
        assert!(needed(PriceCurrency::Any, &page(3.0), halves));
    }

    #[test]
    fn rows_in_a_currency_the_market_has_no_price_for_are_not_compared() {
        // A chance has no worth to set against the exalted listing.
        let alone = [
            listing("chance", 1.0, "chance"),
            listing("e5", 5.0, "exalted"),
        ];
        assert!(!needed(PriceCurrency::Any, &alone, market));
        // The vaal beside it has one: 4 of them, about 29 exalted, are worth more than 5.
        let beside = [
            listing("chance", 1.0, "chance"),
            listing("v4", 4.0, "vaal"),
            listing("e5", 5.0, "exalted"),
        ];
        assert!(needed(PriceCurrency::Any, &beside, market));
    }

    #[test]
    fn no_note_without_a_market_when_the_page_has_exalted_or_divine() {
        // With a market 3 vaal are worth more than 5 exalted; with none there is no worth to
        // compare, and the page has a price in exalted to go by: no note.
        let page = [
            listing("v3", 3.0, "vaal"),
            listing("e5", 5.0, "exalted"),
            listing("v4", 4.0, "vaal"),
        ];
        assert!(needed(PriceCurrency::Any, &page, market), "with a market");
        assert!(!needed(PriceCurrency::Any, &page, no_market), "no market");
    }

    #[test]
    fn no_note_with_a_price_currency_chosen() {
        let beyond_the_bound = [listing("e5", 5.0, "exalted"), listing("v4", 4.0, "vaal")];
        let none_in_exalted = [listing("v4", 4.0, "vaal"), listing("v5", 5.0, "vaal")];
        // Either page says so with the price currency left on any.
        assert!(needed(PriceCurrency::Any, &beyond_the_bound, market));
        assert!(needed(PriceCurrency::Any, &none_in_exalted, market));
        for chosen in [
            PriceCurrency::ExaltedOrDivine,
            PriceCurrency::Exalted,
            PriceCurrency::Divine,
            PriceCurrency::Chaos,
        ] {
            assert!(!needed(chosen, &beyond_the_bound, market), "{chosen:?}");
            assert!(!needed(chosen, &none_in_exalted, market), "{chosen:?}");
        }
    }

    #[test]
    fn no_note_for_a_page_of_exalted_and_divine_alone() {
        // Nothing but the two the note would ask about.
        let page = [listing("d1", 1.0, "divine"), listing("e5", 5.0, "exalted")];
        assert!(!needed(PriceCurrency::Any, &page, market));
        assert!(!needed(PriceCurrency::Any, &page, no_market), "no market");
        assert!(!needed(PriceCurrency::Any, &[], market), "an empty page");
    }
}
