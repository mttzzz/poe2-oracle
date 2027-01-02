//! End-to-end Price Check wire-up: the `Ctrl+E` global hotkey drives
//! `platform::clipboard_poll` + `platform::synth_input` to read a hovered item's clipboard text,
//! `item_parser::parse_clipboard` to parse it, `stat_filters::build_filters` to build a search
//! panel, and `trade_client::route_search` + the matching search/fetch/exchange call to populate
//! results. Windows-only (see `lib.rs`'s `#[cfg(target_os = "windows")]` gate on this module) --
//! every native dependency below (`platform::*`) only exists on that target.
//!
//! State lives on `PriceCheckApp`, the root view `ui::panel` renders. Orchestration (this
//! module) and presentation (`ui::panel`) are deliberately split, matching the
//! plan's own step 9/step 10 module boundary.
//!
//! Every async helper here takes `&Entity<PriceCheckApp>` (a STRONG reference), not
//! `WeakEntity` -- holding a strong `Entity<T>` for the duration of one pipeline run keeps it
//! alive by construction, so `Entity::update`/`read_with` are infallible plain-value calls here,
//! never `Result`-wrapped (unlike the `WeakEntity::upgrade()` the long-lived event tasks in
//! `register_hotkeys` still need, since THEY genuinely must tolerate the window closing).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail, ensure};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, ClipboardItem, Context, Entity, FocusHandle,
    KeyDownEvent, Task,
};
use http_client::HttpClient;
use item_parser::{IndexedCatalog, ItemLanguage, ParseError};
use oracle_protocol::{GemPrice, UsageCount};
use poe2_domain::{ItemRarity, ParsedItem};
use trade_client::catalog::{ItemTypeEntry, StaticCurrency, uniques_of_base};
use trade_client::complexity::{self, Gauge, LeftOut, Light};
use trade_client::cx::{Market, MarketPrice};
use trade_client::private_leagues::{self, PrivateLeague};
use trade_client::rate_limit::RateLimiter;
use trade_client::rates::PriceUnit;
use trade_client::scout::ScoutPrices;
use trade_client::whisper::{self, Action, Answer, Outcome};
use trade_client::{
    AccountStatus, FetchedItem, GroupedListing, League, ListedItem, ListingStatus, PriceCurrency,
    RarityFilter, SearchOutcome, SearchRoute, SearchScope, StatMatch, TradeApiError, TradeSite,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};

use crate::bound_input;
use crate::game_chat;
use crate::gem_prices;
use crate::i18n;
use crate::item_refs::{self, RefKind};
use crate::league_chip;
use crate::league_lookup::{LeagueLookup, Ticket};
use crate::login::{self, Login};
use crate::overlay_layout::{self, PanelSide, PhysicalRect};
use crate::paths;
use crate::platform::game_window::{Foreground, GameScreen};
use crate::platform::{
    check_clock, clipboard_poll, elevation, esc_hook, game_config, game_window, item_art,
    synth_input,
};
use crate::report;
use crate::results_sort::{self, ResultsSort, RowKeys, SortColumn};
use crate::roll_slider::{self, Handle, Slider};
use crate::session::SessionStatus;
use crate::settings::{
    self, Hotkey, LeagueChoice, QuickAction, QuickActionKind, SavedRegex, Settings, WaystoneMark,
};
use crate::tr;
use std::future::Future;

use crate::trade_budget::{
    Budget, Endpoint, FETCH_PAGE_SIZE, FETCH_PAGES, Held, Hold, MAX_REFUSALS, RateLimitedFor,
    WORTH_SAYING,
};
use crate::ui::tour;
use crate::unique_art;
use crate::usage;

/// How long after a burst of foreground changes the hotkey re-checks where the foreground settled.
const FOREGROUND_SETTLE: Duration = Duration::from_millis(250);

/// How long a listing row says its whisper was copied.
const WHISPER_COPIED_SHOWN: Duration = Duration::from_secs(4);

/// How long before its token lapses a listing's action is no longer sent: the request's own trip,
/// so that a press at the last moment doesn't reach the site with a lapsed token.
const TOKEN_MARGIN: Duration = Duration::from_secs(5);

/// How often a drag of the panel by its title bar looks at the pointer: each frame at 120 Hz.
const PANEL_DRAG_POLL: Duration = Duration::from_millis(8);
/// How near the inventory or the stash a drag brings the panel before it sticks to it, in pixels
/// at 96 DPI (`overlay_layout::stuck`).
const PANEL_STICK_REACH: f64 = 16.;

/// How often the primary mouse button is looked at while the panel is shown with
/// `Settings::close_on_click_outside` on (`PriceCheckApp::sync_click_away`): often enough to see
/// even a quick click go down.
const CLICK_AWAY_POLL: Duration = Duration::from_millis(10);

/// How long a loaded exchange market is used before `fetch_market` is asked again: GGG's record
/// gains an hour a few minutes after each hour ends, and asking again costs at most that hour's
/// download (the hours already kept aren't fetched again; poe2scout's copy keeps half an hour).
const MARKET_MAX_AGE: Duration = Duration::from_secs(10 * 60);

/// How often the leagues and catalogs are looked at again while the app runs: a league starts and
/// a patch changes the trade site's data while the app keeps running.
const CATALOG_REFRESH: Duration = Duration::from_secs(3600);
/// How long a cached league list is used before the trade site is asked again.
const LEAGUES_MAX_AGE: Duration = Duration::from_secs(3600);
/// How long cached stat and item catalogs are used before the trade site is asked again.
const CATALOG_MAX_AGE: Duration = Duration::from_secs(6 * 3600);
/// Waits before retrying a first load that failed -- at sign-in the network may not be up yet
/// when autostart runs the app -- the last one repeating.
const BOOTSTRAP_RETRY: [Duration; 4] = [
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
];

/// One results-table row: a seller's listing (repeats at the same price folded in, EE2-style).
/// Presentation formatting (currency icons, relative "N days ago" time) is left to
/// `ui::panel` -- this is parsed data.
#[derive(Debug, Clone)]
pub struct ListingRow {
    /// The id of the row's first listing, which the row's state in the panel -- its copied
    /// whisper, its pressed button -- is kept by: the row's place in the table changes under a
    /// click on a header (`SearchState::Matched::order`), and the state goes with the listing.
    pub id: String,
    pub price_amount: f64,
    pub price_currency: String,
    pub account_name: String,
    pub indexed: String,
    pub account_status: AccountStatus,
    pub instant_buyout: bool,
    /// How many times this seller listed it at this price (EE2's "× N").
    pub listed_times: u32,
    /// The message to the seller, ready for the game's chat; `None` for instant buyout.
    pub whisper: Option<String>,
    /// The trade site's own button the player may press on this listing -- travel to an instant
    /// buyout's hideout, or a whisper to a seller in person -- when the fetch carried its token,
    /// which only a signed-in one does.
    pub action: Option<ListingAction>,
    /// The listed item, drawn the way the game's tooltip draws it when the row is hovered --
    /// shared, so a hover hands it to its tooltip without a copy.
    pub item: Arc<ListedItem>,
}

impl ListingRow {
    /// `group`'s row, its action's token timed from `fetched`: when the fetch that listed it went
    /// out.
    fn new(group: GroupedListing, fetched: Instant) -> Self {
        let listing = group.listing;
        let action = Action::offered(&listing).map(|(kind, token)| ListingAction {
            kind,
            expires: whisper::token_lifetime(token).map(|lifetime| fetched + lifetime),
            token: token.to_owned(),
        });
        let (price_amount, price_currency) = listing.price.unwrap_or((0.0, String::new()));
        ListingRow {
            id: listing.id,
            price_amount,
            price_currency,
            account_name: listing.account_name,
            indexed: listing.indexed,
            account_status: listing.account_status,
            instant_buyout: listing.instant_buyout,
            listed_times: group.listed_times,
            whisper: listing.whisper,
            action,
            item: Arc::new(listing.item),
        }
    }

    /// What the table sorts the row by (`results_sort`).
    fn keys(&self) -> RowKeys<'_> {
        RowKeys {
            price: Some((self.price_amount, &self.price_currency)),
            item_level: self.item.item_level,
            indexed: &self.indexed,
        }
    }
}

/// The trade site's own button on a listing (`trade_client::whisper::Action::offered`), with the
/// token the fetch gave the signed-in account for it.
#[derive(Debug, Clone)]
pub struct ListingAction {
    pub kind: Action,
    token: String,
    /// When the site stops taking the token: its lifetime from the fetch
    /// (`whisper::token_lifetime`); `None` when the token doesn't say.
    expires: Option<Instant>,
}

impl ListingAction {
    /// The token lapses before a press sent now would reach the site.
    fn lapsed(&self) -> bool {
        self.expires
            .is_some_and(|expires| Instant::now() + TOKEN_MARGIN >= expires)
    }
}

/// How far a press of a listing's action has come (`PriceCheckApp::press_listing_action`), as its
/// row says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionState {
    /// Sent; the site hasn't answered yet.
    Sending,
    /// What it came to: the site's answer, or -- before anything was sent -- the rate limit's or
    /// the missing session's.
    Answered(Outcome),
    /// The token lapsed before the press: nothing was sent.
    Lapsed,
}

impl ActionState {
    /// Whether the row's action may be pressed again: once after a travel "in demand" -- the
    /// site's own "Teleport anyway?" -- and after a rate limit or no answer. Never while a press is
    /// out, nor after the site acted or said why it won't.
    pub fn pressable(&self) -> bool {
        matches!(
            self,
            ActionState::Answered(Outcome::InDemand | Outcome::RateLimited(_) | Outcome::NoAnswer)
        )
    }
}

/// Catalog/league bootstrap outcome -- gates whether the hotkey pipeline can do anything useful
/// at all.
pub enum BootstrapState {
    Loading,
    Ready,
    /// No usable catalog at all (first-ever run, offline) -- a blocking error state; the hotkey
    /// pipeline no-ops while in this state rather than attempting a parse against an empty
    /// catalog.
    Failed(String),
}

/// The current pricing outcome for whatever item is currently parsed.
pub enum SearchState {
    NotSearched,
    /// Sitting out the trade API's limits before the next request, counting down. `sign_in`:
    /// signing in would spare the wait or most of it (`trade_budget::Held`), so the panel offers
    /// it.
    RateLimiting {
        wait_secs: u64,
        sign_in: bool,
    },
    Searching,
    Failed(SearchFailure),
    /// Nothing matched; `relaxed` as in `Matched`, when that was the player's relaxed search.
    Empty {
        relaxed: Option<(u32, u32)>,
    },
    Matched {
        /// The search's own match count, listings beyond the fetched page included.
        total: u64,
        /// The listings in the order the trade site gave them: the first page's.
        rows: Vec<ListingRow>,
        /// The rows' places in the table, from the top: indices into `rows`, sorted as the player
        /// chose (`PriceCheckApp::results_sort`). A click on a header sorts again without touching
        /// `rows`, which stay in the site's order for listings of equal value to keep.
        order: Vec<usize>,
        /// Whether `order` was worked out with the exchange market loaded. Where it wasn't -- the
        /// listings came before the market -- the market's arrival sorts them again, once.
        by_market: bool,
        /// The trade site's own results page for this exact search, for the "trade ↗" link.
        trade_url: String,
        /// Found by the relaxed search the player asked for after nothing matched
        /// (`PriceCheckApp::search_one_fewer`): listings with at least `.0` of the `.1` stat rows
        /// asked for.
        relaxed: Option<(u32, u32)>,
        /// Whether the note under "Found:" says cheaper listings in exalted or divine may be
        /// further down (`results_sort::cheaper_may_be_further_down`).
        cheaper_further_down: bool,
        /// What the search left out to be simple enough for the trade site
        /// (`complexity::lighten`), rows by their places in `PriceCheckApp::filters`: the note
        /// over the listings says it (`lighter_note`). Empty for a whole search, and for one that
        /// lost nothing that matters.
        left_out: Vec<LeftOut>,
    },
    /// A Currency Exchange item, priced by GGG's record of the exchange: the exchange is an
    /// auction the trade site's listings don't reflect (`trade_client::SearchRoute::Market`).
    Market(MarketPrice),
    /// An exchange item GGG's record doesn't price -- it didn't trade in the last hours, or the
    /// record is out of reach -- priced by poe2scout instead; its trade listings only when the
    /// player asks (`PriceCheckApp::search_listings`).
    Scouted {
        value: f64,
        unit: PriceUnit,
    },
}

/// What went wrong with a check, shown in place of an item. Kept as what happened rather than as
/// words: the panel says it in the interface language as it draws it ([`Problem::message`]), so a
/// change of language reaches it too.
#[derive(Debug)]
pub enum Problem {
    /// The game runs as administrator and this app doesn't: Windows keeps the app's keys from it
    /// (`platform::elevation`), so a hotkey's copy combo or quick action never arrives.
    GameElevated,
    /// No item text came, and another program holds the copy combo named.
    ComboTaken(String),
    /// The parser rejected the item text -- a gamble offer too -- and where the text was kept
    /// for a report, once it is.
    Unparsed {
        error: ParseError,
        saved: Option<PathBuf>,
    },
}

impl Problem {
    /// The problem in the interface language.
    pub fn message(&self) -> String {
        match self {
            Problem::GameElevated => tr!(
                "The game runs as administrator, and Windows doesn't let PoE2 Oracle press keys \
                 in it: items aren't copied and quick actions aren't typed. Start the game \
                 normally, without “Run as administrator”, or run PoE2 Oracle as administrator \
                 too."
            )
            .to_owned(),
            Problem::ComboTaken(combo) => tr!(
                "The game doesn't copy the item: another program takes {combo} — most often a \
                 graphics card overlay, a screen recorder or Discord. Free the shortcut in that \
                 program's settings.",
                combo = combo
            ),
            Problem::Unparsed { error, saved } => {
                let mut message = describe_parse_error(error);
                if let Some(path) = saved {
                    message.push_str("\n\n");
                    message.push_str(&tr!(
                        "The item's text was saved to {path}",
                        path = path.display()
                    ));
                }
                message
            }
        }
    }

    /// Whether it is an item the parser rejected: one to report (`PriceCheckApp::report_item`),
    /// unlike a gamble offer or a copy combo another program holds.
    pub fn reportable(&self) -> bool {
        matches!(self, Problem::Unparsed { error, .. } if *error != ParseError::Unrevealed)
    }
}

/// Why a search failed, kept as what happened like [`Problem`] and said in the interface language
/// as the panel draws it ([`SearchFailure::message`]).
#[derive(Debug)]
pub enum SearchFailure {
    /// The trade site restricted this IP: the seconds until it takes requests again, if it said.
    RateLimited(Option<u64>),
    /// The wait the trade site's own answers ask for is longer than a request sits out
    /// (`trade_budget::MAX_HOLD_WAIT`): the seconds until it may go again. `sign_in` as in
    /// `SearchState::RateLimiting`.
    Paused { secs: u64, sign_in: bool },
    /// The trade API refused the request, with its HTTP status and message.
    Refused { status: u16, message: String },
    /// The site found the query too complex (`TradeApiError::is_too_complex`), made as simple as
    /// it can be too (`search_within_limit`). With `weighted_sums` it searched a checked «сумма»
    /// row, which the site takes only from a signed-in account (`stat_filters::Session`): the
    /// sign-in the app sent, if any, isn't accepted any more. Without, `signed_in` says whether
    /// signing in is still to try.
    TooComplex {
        weighted_sums: bool,
        signed_in: bool,
    },
    /// The request never got through -- no network, no DNS, a refused or dropped connection: the
    /// player's connection, not the search. With the error's own words.
    Unreachable(String),
    /// Anything else, with the error's own words.
    Other(String),
}

impl SearchFailure {
    /// What a failed search's `err` means for the player; `weighted_sums`: whether the search had
    /// a checked weighted sum; `signed_in`: whether the player is signed in to the site.
    fn of(err: &anyhow::Error, weighted_sums: bool, signed_in: bool) -> Self {
        if let Some(limited) = err.downcast_ref::<RateLimitedFor>() {
            let secs = limited.wait.as_secs();
            return if limited.refused {
                SearchFailure::RateLimited(Some(secs))
            } else {
                SearchFailure::Paused {
                    secs,
                    sign_in: limited.sign_in,
                }
            };
        }
        if let Some(api) = err.downcast_ref::<TradeApiError>() {
            if api.is_rate_limited() {
                return SearchFailure::RateLimited(api.retry_after_secs);
            }
            if api.is_too_complex() {
                return SearchFailure::TooComplex {
                    weighted_sums,
                    signed_in,
                };
            }
            return SearchFailure::Refused {
                status: api.status,
                message: api.message.clone(),
            };
        }
        if err
            .chain()
            .any(|cause| cause.downcast_ref::<std::io::Error>().is_some())
        {
            return SearchFailure::Unreachable(format!("{err:#}"));
        }
        SearchFailure::Other(format!("{err:#}"))
    }

    /// The failure in the interface language.
    pub fn message(&self) -> String {
        match self {
            SearchFailure::RateLimited(retry_after_secs) => rate_limit_message(*retry_after_secs),
            SearchFailure::Paused { secs, .. } => tr!(
                "The trade site's own limit asks for a long wait before the next search. Try \
                 again {when}.\n\nCurrency Exchange prices still work.",
                when = tr!("in {wait}", wait = i18n::duration_secs(*secs))
            ),
            SearchFailure::Refused { status, message } => tr!(
                "The trade API refused the request (HTTP {status}): {message}",
                status = status,
                message = message
            ),
            SearchFailure::TooComplex {
                weighted_sums: true,
                ..
            } => tr!(
                "The trade site searches the “sum” rows only for a signed-in account, and it isn't \
                 accepting this app's sign-in now. Search without them, or sign in again in the \
                 settings, “Account” section."
            )
            .to_owned(),
            SearchFailure::TooComplex {
                weighted_sums: false,
                signed_in: true,
            } => tr!(
                "The trade site finds this search too complex: uncheck some rows and search again."
            )
            .to_owned(),
            SearchFailure::TooComplex {
                weighted_sums: false,
                signed_in: false,
            } => tr!(
                "Without signing in, the trade site doesn't take even a simple search now. Sign \
                 in, or try again later."
            )
            .to_owned(),
            SearchFailure::Unreachable(error) => tr!(
                "Can't reach the trade site — check your internet connection and try again.\n\n\
                 {error}",
                error = error
            ),
            SearchFailure::Other(error) => tr!("Search failed: {error}", error = error),
        }
    }
}

/// Per-filter-row UI state paired 1:1 with `PriceCheckApp.filters` (same index) -- the editable
/// min/max boxes, edited a keystroke at a time by `bound_input::type_key`. A bound the filter
/// doesn't set starts empty (by default the max, as in EE2), and the panel shows a placeholder
/// in its place.
pub struct FilterRowUi {
    pub min_focus: FocusHandle,
    pub max_focus: FocusHandle,
    pub min_text: String,
    pub max_text: String,
    /// Set when the input was just clicked into: the next keystroke replaces the whole value
    /// instead of appending to it -- EE2 selects the value on focus for the same reason.
    pub min_fresh: bool,
    pub max_fresh: bool,
}

impl FilterRowUi {
    fn new(cx: &mut Context<PriceCheckApp>, filter: &stat_filters::SearchFilter) -> Self {
        let bound_text = |bound: Option<f64>, dp: bool| {
            bound
                .map(|value| bound_input::format(value, dp))
                .unwrap_or_default()
        };
        let (min_text, max_text) = match &filter.roll {
            Some(roll) => (bound_text(roll.min, roll.dp), bound_text(roll.max, roll.dp)),
            None => (String::new(), String::new()),
        };
        Self {
            min_focus: cx.focus_handle(),
            max_focus: cx.focus_handle(),
            min_text,
            max_text,
            min_fresh: false,
            max_fresh: false,
        }
    }
}

/// A drag of the panel by its title bar (`PriceCheckApp::begin_panel_drag`): the pointer's x and
/// the panel's rect when it started, the side it's on, and the screen it's kept on.
#[derive(Debug, Clone, Copy)]
struct PanelDrag {
    cursor_x: i32,
    start: PhysicalRect,
    side: PanelSide,
    screen: GameScreen,
}

/// One trade site's localized catalogs: the stat templates `item-parser` matches mod lines
/// against (indexed once, as they load), the exchange-tradable static items `route_search`
/// matches currency-like items against, the base types it recognizes a magic item's base in, and
/// the leagues by their names there. All are in the site's language, so a Russian item needs the
/// Russian site's set.
#[derive(Default)]
struct SiteCatalog {
    stats: IndexedCatalog,
    currencies: Vec<StaticCurrency>,
    /// Each of `currencies`' place by its trade id -- the first, as a search through them finds:
    /// the panel looks icons and names up by id for each row it draws, and it draws a frame for
    /// each step of its transitions.
    currency_at: HashMap<String, usize>,
    item_types: Vec<ItemTypeEntry>,
    leagues: Vec<League>,
}

impl SiteCatalog {
    /// The exchange item with the trade id `id`.
    fn currency(&self, id: &str) -> Option<&StaticCurrency> {
        self.currency_at.get(id).map(|&at| &self.currencies[at])
    }
}

/// An item's two ways to scope its filtered search -- by its category and by its base type --
/// when it has both (`trade_client::switched_scope`), and which one the player chose: EE2's
/// item-type chip. A rare goes by its category by default, which misses what its base is worth.
#[derive(Debug, Clone)]
pub struct ScopeChoice {
    default: SearchScope,
    switched: SearchScope,
    /// The player chose the other scope. Reset for every new item.
    pub switched_on: bool,
}

impl ScopeChoice {
    /// The scope the search goes by now.
    pub fn current(&self) -> &SearchScope {
        if self.switched_on {
            &self.switched
        } else {
            &self.default
        }
    }
}

/// The rarity a non-unique item's filtered search admits, picked from the panel's rarity select:
/// the item's own by default, as `trade_client` chose it (a magic item among magic ones, a rare
/// among rares), or any other non-unique one, or all of them together
/// (`trade_client::rarity_choices`).
#[derive(Debug, Clone, Copy)]
pub struct RarityChoice {
    /// What the select offers, in its order.
    pub choices: [RarityFilter; 4],
    /// The rarity the search admits now. Reset for every new item.
    pub current: RarityFilter,
}

/// A yes/no trade filter the item's own state sets (`trade_client::MiscChoices`) -- unidentified
/// -- which the player can drop for the next search, taking listings either way: the panel's
/// identification chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateChoice {
    /// The state the search asks for.
    pub value: bool,
    /// Whether the search asks for it at all. Reset for every new item.
    pub on: bool,
}

impl StateChoice {
    /// The search matches `value`, as it does by default.
    fn matched(value: bool) -> Self {
        StateChoice { value, on: true }
    }
}

/// Which listings the search takes by a state an item has or not -- corruption, sanctification,
/// fracture (`trade_client::MiscChoices::corrupted`, `sanctified`, `fractured`) -- picked from the
/// panel's select for it: those in the item's own state by default, as PoE Overlay II matches
/// them -- an uncorrupted item among uncorrupted listings, which can still be improved, a
/// corrupted one among corrupted ones -- or those in the other state, or either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFilter {
    Without,
    With,
    Either,
}

impl StateFilter {
    /// What a select offers, in its order.
    pub const CHOICES: [StateFilter; 3] =
        [StateFilter::Without, StateFilter::With, StateFilter::Either];

    /// Listings in the state `has` says.
    fn matching(has: bool) -> Self {
        if has {
            StateFilter::With
        } else {
            StateFilter::Without
        }
    }

    /// The search's filter of the state: `None` takes either.
    fn filter(self) -> Option<bool> {
        match self {
            StateFilter::Without => Some(false),
            StateFilter::With => Some(true),
            StateFilter::Either => None,
        }
    }
}

/// Which unique an unidentified unique item is, where its base has several: the game's text
/// doesn't say -- its art does -- while the trade site knows it of every unidentified listing and
/// finds them by name. Report #10 (2026-10-11): an unidentified corrupted Diamond was priced
/// among all seven unique Diamonds, from 1 exalted (Megalomaniac), where an unidentified The
/// Adorned started at 1000 divine. The price check tells it by the art under the cursor
/// (`unique_art`), and asks the player when the art doesn't tell: nothing is searched for the
/// base's uniques together, whose cheapest says nothing of this one.
#[derive(Debug, Clone, PartialEq)]
pub struct UniqueChoice {
    /// The base's uniques, named in the trade site's language (`catalog::uniques_of_base`).
    pub names: Vec<String>,
    /// The one searched for: told by its art or picked by the player. `None` until then.
    pub picked: Option<usize>,
    pub recognition: Recognition,
}

impl UniqueChoice {
    /// The picked unique's name.
    pub fn picked_name(&self) -> Option<&str> {
        self.picked
            .and_then(|at| self.names.get(at))
            .map(String::as_str)
    }
}

/// How telling an unidentified unique by its art goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Recognition {
    /// Its art is being matched with the base's uniques'.
    Looking,
    /// The art told which one it is (`UniqueChoice::picked`).
    Told,
    /// The art didn't tell: the player is asked, the base's uniques best match first.
    Asking(Vec<usize>),
    /// The player picked it.
    Picked,
}

/// A select of the panel's chip row, whose menu can be open (`ui::panel::nameplate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipMenu {
    Unique,
    Rarity,
    Corruption,
    Sanctification,
    Fracture,
}

pub struct PriceCheckApp {
    http_client: Arc<dyn HttpClient>,
    league: String,
    /// Every league the trade site lists, current first -- what the settings window offers and
    /// `Settings::league` resolves against.
    leagues: Vec<String>,
    /// The signed-in account's PoE 2 private leagues, as pathofexile.com lists them, and how
    /// looking them up goes (`refresh_private_leagues`): on offer in the league menus, each priced
    /// by the public league its page names. Empty while signed out.
    league_lookup: LeagueLookup,
    /// The next lookup of the private leagues by itself (`arm_league_refresh`); dropping it
    /// cancels it.
    league_refresh: Option<Task<()>>,
    /// The player's settings as they apply: as saved, unless the file didn't take the last write
    /// (`save_failure`).
    pub settings: Settings,
    /// Why the settings file didn't take the last write (`save_settings`); `None` once one gets
    /// through.
    save_failure: Option<String>,
    /// Registers the hotkeys (`register_hotkeys`) for the app's lifetime.
    hotkeys: Option<GlobalHotKeyManager>,
    /// The combinations registered right now (`sync_hotkey_registration`): the price check's
    /// while the game or this app's panel is in front, the quick actions' while the game is.
    registered: Vec<Hotkey>,
    /// Combinations the system refused (another program holds them), each logged once.
    refused: Vec<Hotkey>,
    /// The open settings window, if any: opening it again brings this one forward, and the
    /// hotkeys are released meanwhile -- its recorders take key combinations themselves.
    settings_window: Option<AnyWindowHandle>,
    international: SiteCatalog,
    russian: SiteCatalog,
    /// The trade API's request limits as the checks spend them.
    budget: Budget,
    /// How complex a search the trade site takes now, by `stat_filters::Session`: it allows a
    /// signed-in account more.
    gauges: [Gauge; 2],
    /// How the latest search went out: signed in or not (`search_session`).
    searched_as: stat_filters::Session,
    /// Whether the latest search was the relaxed one (`search_one_fewer`).
    searched_one_fewer: bool,
    advanced_mod_desc_key: VIRTUAL_KEY,

    pub bootstrap: BootstrapState,
    pub item: Option<ParsedItem>,
    /// What went wrong with the last check -- an item the parser rejected, a copy combo another
    /// program holds -- shown in place of an item.
    pub problem: Option<Problem>,
    /// The rows of the item's filtered search; none for an item priced or searched otherwise
    /// (`SearchRoute::Market`, `SearchRoute::Exact`), which no row would change.
    pub filters: Vec<stat_filters::SearchFilter>,
    pub filter_ui: Vec<FilterRowUi>,
    /// How the rows were set up (`choose_profile`): the item's own default profile
    /// (`SearchProfile::default_for`) when it opens. `None` for an item its search doesn't price
    /// by the rows -- an exchange item, or one searched by its exact type -- and for a trial item,
    /// whose one row no profile but Crafting Base changes, which only drops it.
    pub profile: Option<stat_filters::SearchProfile>,
    /// The row whose roll slider handle the player is dragging (`begin_roll_drag`).
    pub roll_drag: Option<usize>,
    pub search: SearchState,
    pub visible: bool,
    /// A hotkey's price check or quick action is under way, until the player's own clipboard is
    /// back: an update's restart waits for it (`updates`).
    pub hotkey_busy: bool,
    /// The title bar's league menu is open (`ui::panel::title_bar`).
    pub league_menu: bool,
    /// The profile select's menu is open (`ui::panel::results`).
    pub profile_menu: bool,
    /// The chip-row select whose menu is open (`ui::panel::nameplate`).
    pub chip_menu: Option<ChipMenu>,
    /// The item trades on the Currency Exchange: priced from the market alone -- no filters, no
    /// trade search (`SearchRoute::Market`).
    pub priced_by_market: bool,
    /// Where the panel belongs for the current check (EE2 placement, or where the player dragged
    /// it on that side; physical pixels) -- the app's window wrapper (`app.rs`'s
    /// `PriceCheckRoot`) moves the OS window here. `None` until the first check.
    pub placement: Option<PhysicalRect>,
    /// The side of the game `placement` is on: the side whose place a drag of the panel sets.
    panel_side: Option<PanelSide>,
    /// The drag of the panel by its title bar under way (`begin_panel_drag`).
    panel_drag: Option<PanelDrag>,
    /// The watch for a click in the game outside the panel is running (`sync_click_away`): one at
    /// most, which `click_away` ends once there is nothing left to watch.
    click_away_watch: bool,
    /// Checks shown so far: each one plays the panel's appearance again (`ui::panel`).
    pub appearances: u64,
    /// The panel's parts, which GPUI draws from their last frame while nothing in them changes
    /// (`ui::panel`'s render places them).
    pub(crate) panel_parts: crate::ui::panel::Parts,
    /// Which sellers the search asks for -- the trade site's "Instant Buyout" / "In Person"
    /// choice, PoE Overlay II's status dropdown. Starts at the settings' default sellers for every
    /// new item.
    pub listing_status: ListingStatus,
    /// The currency listings' prices must be in; kept from check to check, like EE2's.
    pub price_currency: PriceCurrency,
    /// How the results table is sorted: by price, cheapest first, for every new check; a click on
    /// a header changes it (`sort_results_by`), and the searches that follow for the same item
    /// keep it.
    pub results_sort: ResultsSort,
    /// Whether the rows EE2 hides (`SearchFilter::hidden`) are listed -- its "Hidden" toggle,
    /// PoE Overlay II's "show hidden mods". Reset for every new item.
    pub show_hidden: bool,
    /// The item's search by its category or by its base type, when it can go by either.
    pub scope: Option<ScopeChoice>,
    /// Which listings the search takes by corruption, where it matches the item's state at all
    /// (`StateFilter`). Reset for every new item.
    pub corruption: Option<StateFilter>,
    /// Which listings a sanctified item's search takes by sanctification: sanctified ones by
    /// default (`StateFilter`). Sanctified listings stay out of other items' searches with no
    /// select: what a buyer compares an item with is items that can still be modified, and the
    /// chip row stays short. Player report #11 (2026-10-12): a sanctified amulet was searched
    /// among sanctified listings only, with nothing to change it. Reset for every new item.
    pub sanctification: Option<StateFilter>,
    /// Which listings a fractured item's search takes by fracture: fractured ones by default
    /// (`StateFilter`). Fractured listings stay out of other items' searches with no select, as
    /// sanctified ones do (`trade_client::MiscChoices`, player report #14). Reset for every new
    /// item.
    pub fracture: Option<StateFilter>,
    /// An unidentified item's search among unidentified listings
    /// (`trade_client::MiscChoices::identified`), or, dropped by the player, identified ones too.
    pub identification: Option<StateChoice>,
    /// Which unique an unidentified unique item is, where its base has several. Reset for every
    /// new item.
    pub unique: Option<UniqueChoice>,
    /// The unique an unidentified unique item is where its base has only the one: nothing to pick.
    /// Named in the trade site's language, reset for every new item.
    pub only_unique: Option<String>,
    /// The rarity a non-unique item's search admits, where the player can pick it.
    pub rarity: Option<RarityChoice>,
    /// The player asked for an exchange item's trade listings where poe2scout priced it
    /// (`search_listings`): its searches go to the trade site. Reset for every new item.
    listings_wanted: bool,
    /// The next search is the relaxed one the player asked for after nothing matched
    /// (`search_one_fewer`): all the checked stat rows but one.
    one_fewer_next: bool,
    /// The last checked item's text, as the game copied it -- parsed or not: what a report of a
    /// misread or mispriced item carries (`report_item`).
    item_text: Option<String>,
    /// The listing whose whisper was just copied -- the search generation that listed it and its
    /// id -- which the row says for a few seconds.
    copied_whisper: Option<(u64, String)>,
    /// The trade site's actions pressed on the listings shown now (`press_listing_action`): each
    /// listing's id and how far its press has come. Emptied by every search.
    listing_actions: Vec<(String, ActionState)>,
    /// Bumped by every search: only the newest one may write `search` -- a slower, older search
    /// (an earlier item, or filters since edited) must not overwrite what the panel now shows.
    search_generation: u64,
    /// Bumped by every check: the unique art's verdict (`recognize_unique`) is only the check's it
    /// was read for -- two unidentified uniques of one base can have the very same text.
    check_generation: u64,
    /// Recent searches' listings by `search_key`, newest last, each with when it arrived: a
    /// repeated search within `SEARCH_CACHE_TTL` is answered without the trade API.
    search_cache: Vec<(String, Instant, SearchResults)>,

    /// Site the displayed item was parsed for; its searches go to the same site, because the
    /// `Exact` search and the exchange catalog `Market` routing match localized names.
    site: TradeSite,
    /// The league's exchange market -- GGG's prices of exchange items and poe2scout's of the rest,
    /// and the rates listing prices are normalized with -- and when it was loaded
    /// (reloaded after `MARKET_MAX_AGE`). A private league's is its reference league's
    /// (`market_league`). Shared: each search that uses it takes a handle, not a copy of its
    /// thousands of entries.
    market: Option<(Arc<Market>, Instant)>,
    /// The league whose days of GGG's week are being downloaded (`load_week`), a private league's
    /// reference league.
    week_loading: Option<String>,
    /// The league's poe2scout prices of uniques, which the exchange doesn't trade, and when they
    /// were loaded (reloaded after `MARKET_MAX_AGE`, like the market); a private league's, its
    /// reference league's.
    scout: Option<(ScoutPrices, Instant)>,
}

impl PriceCheckApp {
    /// Placeholder state shown immediately when the window opens, before `bootstrap` resolves.
    fn loading(http_client: Arc<dyn HttpClient>, settings: Settings) -> Self {
        Self {
            http_client,
            league: String::new(),
            leagues: Vec::new(),
            league_lookup: LeagueLookup::default(),
            league_refresh: None,
            listing_status: settings.listing_status.into(),
            price_currency: PriceCurrency::Any,
            results_sort: ResultsSort::default(),
            settings,
            save_failure: None,
            hotkeys: None,
            registered: Vec::new(),
            refused: Vec::new(),
            settings_window: None,
            international: SiteCatalog::default(),
            russian: SiteCatalog::default(),
            budget: Budget::default(),
            advanced_mod_desc_key: VIRTUAL_KEY(game_config::read().advanced_mod_desc_key),
            bootstrap: BootstrapState::Loading,
            item: None,
            problem: None,
            filters: Vec::new(),
            filter_ui: Vec::new(),
            profile: None,
            roll_drag: None,
            search: SearchState::NotSearched,
            visible: false,
            hotkey_busy: false,
            league_menu: false,
            profile_menu: false,
            chip_menu: None,
            priced_by_market: false,
            placement: None,
            panel_side: None,
            panel_drag: None,
            click_away_watch: false,
            appearances: 0,
            panel_parts: Default::default(),
            show_hidden: false,
            scope: None,
            corruption: None,
            sanctification: None,
            fracture: None,
            identification: None,
            unique: None,
            only_unique: None,
            rarity: None,
            listings_wanted: false,
            one_fewer_next: false,
            item_text: None,
            copied_whisper: None,
            listing_actions: Vec::new(),
            search_generation: 0,
            check_generation: 0,
            search_cache: Vec::new(),
            gauges: Default::default(),
            searched_as: stat_filters::Session::Anonymous,
            searched_one_fewer: false,
            site: TradeSite::International,
            market: None,
            week_loading: None,
            scout: None,
        }
    }

    /// The current league name, for the panel header. Empty until `bootstrap` resolves.
    pub fn league(&self) -> &str {
        &self.league
    }

    /// How complex a search the trade site takes now from `session`.
    fn gauge(&mut self, session: stat_filters::Session) -> &mut Gauge {
        &mut self.gauges[session as usize]
    }

    /// The player signed in, and the trade site takes more searches from them, and more complex
    /// ones. The search they made as a visitor goes out again if it was made simpler or refused as
    /// too complex, or is still waiting for the site's limits: what the panel offered to sign in
    /// for.
    fn search_again_signed_in(&mut self, cx: &mut Context<Self>) {
        self.budget.sign_in();
        let held_up = match &self.search {
            SearchState::Matched { left_out, .. } => !left_out.is_empty(),
            SearchState::RateLimiting { .. } => true,
            SearchState::Failed(failure) => matches!(
                failure,
                SearchFailure::TooComplex { .. } | SearchFailure::Paused { sign_in: true, .. }
            ),
            _ => false,
        };
        if self.visible && held_up && self.searched_as == stat_filters::Session::Anonymous {
            self.one_fewer_next = self.searched_one_fewer;
            self.spawn_search(cx);
        }
    }

    /// Every league the trade site lists, current first. Empty until `bootstrap` resolves.
    pub fn leagues(&self) -> &[String] {
        &self.leagues
    }

    /// The signed-in account's PoE 2 private leagues; empty while signed out or until they load.
    pub fn private_leagues(&self) -> &[PrivateLeague] {
        self.league_lookup.leagues()
    }

    /// The account's private leagues and how looking them up goes, as the settings window's
    /// Account section says it.
    pub fn league_lookup(&self) -> &LeagueLookup {
        &self.league_lookup
    }

    /// The trade site's leagues named in the interface language (`i18n::lang`): the Russian
    /// site's list for a Russian interface, the international one's otherwise.
    pub fn league_names(&self) -> &[League] {
        &self.catalog(i18n::lang().trade_site()).leagues
    }

    /// The league whose exchange market and poe2scout prices stand for the current one's: itself,
    /// or for a private league the public one it's made from (`league_chip::market_league`).
    pub fn market_league(&self) -> &str {
        league_chip::market_league(&self.league, &self.leagues, self.league_lookup.leagues())
    }

    /// The public league a private one's prices come from, named in the interface language;
    /// `None` while the league prices by its own market.
    pub fn reference_league_name(&self) -> Option<&str> {
        let market = self.market_league();
        (market != self.league).then(|| league_chip::league_name(market, self.league_names()))
    }

    /// The open settings window, if any.
    pub fn settings_window(&self) -> Option<AnyWindowHandle> {
        self.settings_window
    }

    /// The combinations this app holds as global hotkeys now (`sync_hotkey_registration`).
    pub fn held_hotkeys(&self) -> &[Hotkey] {
        &self.registered
    }

    /// Records the settings window opening (`Some`) or closing (`None`). The hotkey follows at
    /// once: released while the window is open, so its recorder can take the combination, and
    /// held again after.
    pub fn set_settings_window(&mut self, window: Option<AnyWindowHandle>) {
        self.settings_window = window;
        self.sync_hotkey_registration(game_window::foreground());
    }

    /// The app's side of the diagnostics (`diagnostics::collect`): what it priced against and
    /// what state the hotkey and the last check are in. The settings file goes into the
    /// diagnostics whole, so they aren't repeated here.
    pub fn diagnostics_summary(&self) -> String {
        let catalog = match &self.bootstrap {
            BootstrapState::Loading => "loading".to_owned(),
            BootstrapState::Ready => {
                let counts = |catalog: &SiteCatalog| {
                    format!(
                        "{} stats, {} exchange items, {} base types",
                        catalog.stats.stats.len(),
                        catalog.currencies.len(),
                        catalog.item_types.len()
                    )
                };
                format!(
                    "ready -- international: {}; russian: {}",
                    counts(&self.international),
                    counts(&self.russian)
                )
            }
            BootstrapState::Failed(err) => format!("failed: {err}"),
        };
        let market = match &self.market {
            Some((market, loaded)) => format!(
                "loaded {} min ago, 1 divine = {:.1} exalted = {:.2} chaos",
                loaded.elapsed().as_secs() / 60,
                market.exalted_per_divine,
                market.chaos_per_divine
            ),
            None => "not loaded".to_owned(),
        };
        let hotkey = format!(
            "{}; held: {}{}; refused (another program holds them): {}",
            self.settings.hotkey,
            hotkey_list(&self.registered),
            if self.settings_window.is_some() {
                " (the settings window is open)"
            } else {
                ""
            },
            hotkey_list(&self.refused)
        );
        let last_check = match (&self.item, &self.problem) {
            (Some(item), _) => format!(
                "{} / {} [{}] on the {:?} site",
                item.name,
                item.base_type.as_deref().unwrap_or("-"),
                item.category
                    .as_ref()
                    .map_or("-", |category| category.id.as_str()),
                self.site
            ),
            (None, Some(problem)) => format!("not parsed: {}", problem.message()),
            (None, None) => "none yet".to_owned(),
        };
        format!(
            "[app]\nleague: {}\nleagues listed: {}\ncatalog: {catalog}\nmarket: {market}\n\
             hotkey: {hotkey}\nlast check: {last_check}\nsearches cached: {}\n",
            self.league,
            self.leagues.join(", "),
            self.search_cache.len()
        )
    }

    /// Shows `problem` in the panel in place of an item: what went wrong with the check.
    fn show_problem(&mut self, problem: Problem) {
        self.item = None;
        self.priced_by_market = false;
        self.filters.clear();
        self.filter_ui.clear();
        self.profile = None;
        self.profile_menu = false;
        self.chip_menu = None;
        self.roll_drag = None;
        self.problem = Some(problem);
        self.search = SearchState::NotSearched;
    }

    /// Takes over the settings the player just changed, for the caller to write as taken
    /// (`save_settings`). The hotkeys and the league change at once; listing status and client
    /// language apply from the next check, as in EE2. A hotkey another program already holds is
    /// refused -- the price check keeps its old one, a quick action goes without -- so the file
    /// never names a dead combination.
    pub fn apply_settings(&mut self, new: Settings, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.settings, new);
        self.refuse_taken_hotkeys(&old);
        self.sync_hotkey_registration(game_window::foreground());
        self.follow_league(cx);
        if self.settings.interface_language != old.interface_language
            && crate::i18n::apply(self.settings.interface_language)
        {
            cx.refresh_windows();
        }
        if self.settings.private_leagues_refresh_minutes != old.private_leagues_refresh_minutes {
            self.arm_league_refresh(cx);
        }
        cx.notify();
    }

    /// Writes the settings as they stand. What changed applies whether or not the file takes it;
    /// a write it didn't take would be lost at the next launch, so the settings window says so
    /// (`save_failure`) until a later one gets through -- with the system's own reason, in the
    /// system's language; the log keeps the whole chain, file path included.
    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        let failure = settings::save(&self.settings).err().map(|err| {
            log::warn!("saving the settings failed: {err:#}");
            err.root_cause().to_string()
        });
        if self.save_failure != failure {
            self.save_failure = failure;
            cx.notify();
        }
    }

    /// Why the settings file didn't take the last write, until one gets through.
    pub fn save_failure(&self) -> Option<&str> {
        self.save_failure.as_deref()
    }

    /// Takes the league the player picked in the title bar's league menu: into the settings,
    /// saved at once, and followed (`follow_league`) -- which searches again only when the pick
    /// moves searches to another league.
    pub fn choose_league(&mut self, choice: LeagueChoice, cx: &mut Context<Self>) {
        self.league_menu = false;
        if choice != self.settings.league {
            self.settings.league = choice;
            self.save_settings(cx);
            self.follow_league(cx);
        }
        cx.notify();
    }

    /// Opens or closes the title bar's league menu.
    pub fn set_league_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.league_menu = open;
        cx.notify();
    }

    /// Looks up the signed-in account's private leagues on pathofexile.com
    /// (`trade_client::private_leagues::mine`): when the site accepts the session, or couldn't be
    /// asked about it; whenever the settings window opens -- the player may have joined one
    /// since; every `Settings::private_leagues_refresh` by itself (`arm_league_refresh`); and when
    /// the player presses «Обновить» (`asked`). One at a time (`LeagueLookup::start`). Signed out,
    /// they're forgotten, and none is looked up by itself.
    pub fn refresh_private_leagues(&mut self, asked: bool, cx: &mut Context<Self>) {
        if signed_out(cx) {
            self.league_refresh = None;
            if self.league_lookup.forget() {
                cx.notify();
            }
            return;
        }
        let started = self.league_lookup.start(asked);
        if started.is_some() || asked {
            cx.notify();
        }
        // Otherwise one is under way: a press has made it the player's.
        let Some(ticket) = started else {
            return;
        };
        let client = self.http_client.clone();
        cx.spawn(async move |this, cx| {
            let answer = private_leagues::mine(&client).await;
            let _ = this.update(cx, |app, cx| app.take_private_leagues(ticket, answer, cx));
        })
        .detach();
    }

    /// A lookup's answer, unless a sign-out came since (`LeagueLookup::finish`): the leagues it
    /// found take the old ones' place, or -- for no answer -- the old ones stay. Should the league
    /// searched be one of them, priced by another public league than before, its market loads
    /// again from that one. The next lookup by itself is due from now.
    fn take_private_leagues(
        &mut self,
        ticket: Ticket,
        answer: Result<Vec<PrivateLeague>>,
        cx: &mut Context<Self>,
    ) {
        let answer = match answer {
            Ok(leagues) => {
                log::info!("private leagues on pathofexile.com: {}", leagues.len());
                Ok(leagues)
            }
            Err(err) => {
                log::warn!("loading the account's private leagues failed: {err:#}");
                Err(format!("{err:#}"))
            }
        };
        let before = self.market_league().to_owned();
        if !self.league_lookup.finish(ticket, answer, Instant::now()) {
            return;
        }
        let after = self.market_league();
        if after != before {
            log::info!(
                "{} is private: its exchange items are priced by {after}",
                self.league
            );
            self.market = None;
            self.scout = None;
            self.spawn_market_load(false, cx);
        }
        self.arm_league_refresh(cx);
        cx.notify();
    }

    /// Arms the next lookup of the private leagues by itself: `Settings::private_leagues_refresh`
    /// after the last one ended, at once if that's past (`LeagueLookup::due_in`) -- while there's a
    /// session to look with. Set to never, or signed out, it's disarmed. Each lookup's end arms it
    /// anew, and so does a change of the setting.
    fn arm_league_refresh(&mut self, cx: &mut Context<Self>) {
        self.league_refresh = None;
        let Some(every) = self.settings.private_leagues_refresh() else {
            return;
        };
        if signed_out(cx) {
            return;
        }
        let wait = self.league_lookup.due_in(every, Instant::now());
        self.league_refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |app, cx| app.refresh_private_leagues(false, cx));
        }));
    }

    /// Makes the league the settings resolve to the one searches go to, when it isn't already:
    /// its exchange market and poe2scout's prices load, and the item the panel shows is priced in
    /// it again -- once. A hidden panel's item isn't: the next check searches anew anyway.
    fn follow_league(&mut self, cx: &mut Context<Self>) {
        let Some(league) = self.settings.league.resolve(&self.leagues) else {
            return;
        };
        if league == self.league {
            return;
        }
        if !self.league.is_empty() {
            log::info!("league {} -> {league}", self.league);
        }
        let market =
            league_chip::market_league(league, &self.leagues, self.league_lookup.leagues());
        if market != league {
            log::info!("{league} is private: its exchange items are priced by {market}");
        }
        self.league = league.to_owned();
        self.market = None;
        self.scout = None;
        let reprice = self.visible && self.item.is_some();
        // A trade search needs the market only for its rows' exchange-rate equivalents, after its
        // listings: it runs alongside the load. An exchange item's price is that market, so its
        // search follows the load rather than loading the market a second time.
        if reprice && !self.priced_by_market {
            self.spawn_search(cx);
        }
        self.spawn_market_load(reprice && self.priced_by_market, cx);
    }

    /// Tries each combination the settings brought in (one `old` didn't have) against the rest of
    /// the system, and takes back those another program holds: the price check's goes back to
    /// `old`'s, a quick action's to none. Everything this app holds is released first, so only
    /// other programs answer; `sync_hotkey_registration` holds what's wanted again after.
    fn refuse_taken_hotkeys(&mut self, old: &Settings) {
        let Some(manager) = &self.hotkeys else {
            return;
        };
        for hotkey in self.registered.drain(..) {
            let _ = manager.unregister(hotkey.to_global());
        }
        let known: Vec<Hotkey> = std::iter::once(old.hotkey)
            .chain(old.quick_actions.iter().filter_map(|action| action.hotkey))
            .chain(old.regexes.iter().filter_map(|regex| regex.hotkey))
            .collect();
        let free = |hotkey: Hotkey| {
            known.contains(&hotkey)
                || match manager.register(hotkey.to_global()) {
                    Ok(()) => {
                        let _ = manager.unregister(hotkey.to_global());
                        true
                    }
                    Err(err) => {
                        log::warn!("the {hotkey} hotkey is taken by another program: {err}");
                        false
                    }
                }
        };
        if !free(self.settings.hotkey) {
            self.settings.hotkey = old.hotkey;
        }
        for action in &mut self.settings.quick_actions {
            // The price check's hotkey may just have gone back to one an action now has.
            if let Some(hotkey) = action.hotkey
                && (hotkey == self.settings.hotkey || !free(hotkey))
            {
                action.hotkey = None;
            }
        }
        for regex in &mut self.settings.regexes {
            // The price check's hotkey may just have gone back to one an expression now has.
            if let Some(hotkey) = regex.hotkey
                && (hotkey == self.settings.hotkey || !free(hotkey))
            {
                regex.hotkey = None;
            }
        }
    }

    /// Holds each hotkey only while its keys are for this app, and releases it otherwise -- a
    /// registered hotkey is global and swallows its keys wherever they're pressed. The price
    /// check's: the game in front, or this app's panel (the player clicked into it) with no
    /// settings window open. The quick actions': the game in front only, since they type into
    /// it. Anywhere else -- a browser, a chat -- the combinations are the other program's, as
    /// with EE2's in-game-only shortcuts, and the settings window's recorders can take them too.
    fn sync_hotkey_registration(&mut self, foreground: Foreground) {
        let price_check = match foreground {
            Foreground::Game => true,
            Foreground::ThisApp => self.settings_window.is_none(),
            Foreground::Other => false,
        };
        let mut wanted = Vec::new();
        if price_check {
            wanted.push(self.settings.hotkey);
        }
        if foreground == Foreground::Game {
            wanted.extend(
                self.settings
                    .quick_actions
                    .iter()
                    .filter_map(|action| action.hotkey),
            );
            wanted.extend(
                self.settings
                    .regexes
                    .iter()
                    .filter_map(|regex| regex.hotkey),
            );
        }
        let Some(manager) = &self.hotkeys else {
            return;
        };
        let mut released = Vec::new();
        self.registered.retain(|&hotkey| {
            if wanted.contains(&hotkey) {
                return true;
            }
            if let Err(err) = manager.unregister(hotkey.to_global()) {
                log::warn!("releasing the {hotkey} hotkey failed: {err}");
            }
            released.push(hotkey);
            false
        });
        let mut held = Vec::new();
        for hotkey in wanted {
            if self.registered.contains(&hotkey) {
                continue;
            }
            match manager.register(hotkey.to_global()) {
                Ok(()) => {
                    self.registered.push(hotkey);
                    self.refused.retain(|&refused| refused != hotkey);
                    held.push(hotkey);
                }
                // Retried on the next change of foreground; said once.
                Err(err) if !self.refused.contains(&hotkey) => {
                    log::warn!("the {hotkey} hotkey is taken by another program: {err}");
                    self.refused.push(hotkey);
                }
                Err(_) => {}
            }
        }
        for (change, hotkeys) in [("held", held), ("released", released)] {
            if !hotkeys.is_empty() {
                log::info!(
                    "{} {change} ({foreground:?} in front)",
                    hotkey_list(&hotkeys)
                );
            }
        }
        // One press of a quick action's key types once (`quick_action::KEY_PRESSES`): the
        // keyboard hook counts the presses while any of their hotkeys is held, and only then.
        esc_hook::count_presses(
            self.settings.quick_actions.iter().any(|action| {
                action
                    .hotkey
                    .is_some_and(|hotkey| self.registered.contains(&hotkey))
            }) || self.settings.regexes.iter().any(|regex| {
                regex
                    .hotkey
                    .is_some_and(|hotkey| self.registered.contains(&hotkey))
            }),
        );
    }

    /// What a press of the hotkey with `id` is for. Nothing while the settings window is open:
    /// its recorders own key combinations then -- the current ones included.
    fn pressed(&self, id: u32) -> Option<Pressed> {
        if self.settings_window.is_some() {
            return None;
        }
        if id == self.settings.hotkey.to_global().id() {
            return Some(Pressed::PriceCheck);
        }
        if let Some(action) = self.settings.quick_actions.iter().find(|action| {
            action
                .hotkey
                .is_some_and(|hotkey| hotkey.to_global().id() == id)
        }) {
            return Some(Pressed::QuickAction(action.clone()));
        }
        self.settings
            .regexes
            .iter()
            .find(|regex| {
                regex
                    .hotkey
                    .is_some_and(|hotkey| hotkey.to_global().id() == id)
            })
            .cloned()
            .map(Pressed::Regex)
    }

    /// The listings a search with `key` got within `SEARCH_CACHE_TTL`, if any.
    fn cached_results(&self, key: &str) -> Option<SearchResults> {
        self.search_cache
            .iter()
            .rev()
            .find(|(cached, at, _)| cached == key && at.elapsed() < SEARCH_CACHE_TTL)
            .map(|(_, _, results)| results.clone())
    }

    /// Keeps a search's listings for `cached_results`, dropping the oldest beyond
    /// `SEARCH_CACHE_ENTRIES`.
    fn remember_results(&mut self, key: String, results: SearchResults) {
        self.search_cache.retain(|(cached, _, _)| *cached != key);
        self.search_cache.push((key, Instant::now(), results));
        if self.search_cache.len() > SEARCH_CACHE_ENTRIES {
            self.search_cache.remove(0);
        }
    }

    /// Loads (or refreshes) the current league's exchange market, then its poe2scout prices of
    /// uniques, in the background -- searching again in between when `then_search`, if the league
    /// is still this one: a search that prices the item from the market finds it loaded.
    fn spawn_market_load(&self, then_search: bool, cx: &mut Context<Self>) {
        let client = self.http_client.clone();
        let league = self.league.clone();
        cx.spawn(async move |this, cx| {
            let Some(view) = this.upgrade() else {
                return;
            };
            if let Err(err) = current_market(&view, cx, &client, &league).await {
                log::warn!("{err:#}");
            }
            if then_search && view.read_with(cx, |state, _| state.league == league) {
                run_search(&view, cx).await;
            }
            if let Err(err) = current_scout(&view, cx, &client, &league).await {
                log::warn!("{err:#}");
            }
        })
        .detach();
    }

    /// Takes in a load of both sites' catalogs, leagues included (`bootstrap_catalogs`). The
    /// first readies the app; a later one refreshes it and follows the league the settings
    /// resolve to, as when a new league starts and "current" moves to it. A failed refresh keeps
    /// what the app has; a failed first load stays `BootstrapState::Failed` until a retry
    /// succeeds.
    fn apply_bootstrap(
        &mut self,
        result: Result<(SiteCatalog, SiteCatalog)>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok((international, russian)) => {
                // Every site lists the same ids in the same order; the international one's are
                // what searches go by.
                self.leagues = international
                    .leagues
                    .iter()
                    .map(|league| league.id.clone())
                    .collect();
                self.international = international;
                self.russian = russian;
                // Once: from here the hotkey prices items (the log's time says how long it took).
                if !matches!(self.bootstrap, BootstrapState::Ready) {
                    log::info!(
                        "ready to price items: {} leagues listed",
                        self.leagues.len()
                    );
                }
                self.bootstrap = BootstrapState::Ready;
                // The market loads up front: exchange items then price instantly, and the title
                // bar shows the divine rate from the start.
                self.follow_league(cx);
            }
            Err(err) => {
                log::warn!("loading the catalogs failed: {err:#}");
                if !matches!(self.bootstrap, BootstrapState::Ready) {
                    self.bootstrap = BootstrapState::Failed(format!("{err:#}"));
                }
            }
        }
        cx.notify();
    }

    /// Loads the catalogs and leagues again now, for a check the player made while the first
    /// load had failed; the refresh loop (`create_app`) keeps retrying meanwhile anyway.
    fn retry_bootstrap(&mut self, cx: &mut Context<Self>) {
        self.bootstrap = BootstrapState::Loading;
        let client = self.http_client.clone();
        cx.spawn(async move |this, cx| {
            let result = bootstrap_catalogs(&client).await;
            this.update(cx, |state, cx| state.apply_bootstrap(result, cx))
                .ok();
        })
        .detach();
    }

    /// poe2scout's price of `item` when it's an identified unique poe2scout prices, in the unit it
    /// reads best in (`ScoutPrices::unique_price`).
    pub fn scout_unique_price(&self, item: &ParsedItem) -> Option<(f64, PriceUnit)> {
        if item.rarity != Some(ItemRarity::Unique) {
            return None;
        }
        let (scout, _) = self.scout.as_ref()?;
        // poe2scout knows uniques by their English names; an unidentified one's name is its base.
        let name = item_refs::lookup(RefKind::Unique, &item.name)?.ref_name;
        scout.unique_price(name)
    }

    /// The trade site the displayed item was parsed for -- its language, too.
    pub fn trade_site(&self) -> TradeSite {
        self.site
    }

    /// The game client's language as far as the app knows it: the last checked item's, else the
    /// one the player set -- what a report says the client is.
    pub fn item_language(&self) -> Option<ItemLanguage> {
        if self.item_text.is_some() {
            Some(match self.site {
                TradeSite::International => ItemLanguage::English,
                TradeSite::Russian => ItemLanguage::Russian,
            })
        } else {
            self.settings.client_language.item_language()
        }
    }

    /// Opens the report window (`app::open_report`) about the last checked item -- misread, or
    /// priced wrong -- with its text as the game copied it: the price panel's «сообщить о
    /// проблеме» and the unreadable item's «Сообщить о проблеме».
    pub fn report_item(&self, cx: &mut Context<Self>) {
        let Some(text) = &self.item_text else {
            return;
        };
        let name = self
            .item
            .as_ref()
            .map_or(tr!("not recognized"), |item| item.name.as_str());
        let request = report::Request::item(name.to_owned(), text.clone());
        // Not from inside this entity's update: the window reads the app as it opens.
        let app = cx.entity();
        cx.defer(move |cx| crate::app::open_report(&app, request, cx));
    }

    /// Toggles one filter's checkbox. Does NOT trigger a re-search on its own (matches the
    /// reference's own lack of any debounce/auto-search-on-edit -- see `run_search`'s doc
    /// comment). A checked property is shown, as a profile's is: a minor DPS share checked from a
    /// mod it counts would otherwise be searched out of sight.
    pub fn toggle_filter(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(filter) = self.filters.get_mut(row) {
            filter.enabled = !filter.enabled;
            if filter.tag == stat_filters::FilterTag::Property {
                filter.hidden &= !filter.enabled;
            }
            cx.notify();
        }
    }

    /// Checks every listed row a search can use, or -- when all already are -- unchecks them
    /// all: Sidekick's "check all / uncheck all". Rows EE2 hides stay as they are; like a
    /// checkbox, it takes effect with the next search.
    pub fn toggle_all_filters(&mut self, cx: &mut Context<Self>) {
        let listed = |filter: &stat_filters::SearchFilter| filter.searchable() && !filter.hidden;
        let check = !self
            .filters
            .iter()
            .filter(|filter| listed(filter))
            .all(|filter| filter.enabled);
        for filter in self.filters.iter_mut().filter(|filter| listed(filter)) {
            filter.enabled = check;
        }
        cx.notify();
    }

    /// Lists or folds away the rows EE2 hides.
    pub fn toggle_show_hidden(&mut self, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        cx.notify();
    }

    /// Switches the search between the item's category and its base type (`ScopeChoice`); like a
    /// filter's checkbox, it takes effect with the next search.
    pub fn toggle_scope(&mut self, cx: &mut Context<Self>) {
        if let Some(choice) = &mut self.scope {
            choice.switched_on = !choice.switched_on;
            cx.notify();
        }
    }

    /// Searches at once among the listings the player picked from the corruption select
    /// (`StateFilter::CHOICES`, by index).
    pub fn choose_corruption(&mut self, at: usize, cx: &mut Context<Self>) {
        self.choose_state(|app| &mut app.corruption, at, cx);
    }

    /// Searches at once among the listings the player picked from the sanctification select
    /// (`StateFilter::CHOICES`, by index).
    pub fn choose_sanctification(&mut self, at: usize, cx: &mut Context<Self>) {
        self.choose_state(|app| &mut app.sanctification, at, cx);
    }

    /// Searches at once among the listings the player picked from the fracture select
    /// (`StateFilter::CHOICES`, by index).
    pub fn choose_fracture(&mut self, at: usize, cx: &mut Context<Self>) {
        self.choose_state(|app| &mut app.fracture, at, cx);
    }

    /// Sets the choice of the state select whose field `select` gives to `StateFilter::CHOICES`'s
    /// `at`th and searches at once.
    fn choose_state(
        &mut self,
        select: fn(&mut Self) -> &mut Option<StateFilter>,
        at: usize,
        cx: &mut Context<Self>,
    ) {
        self.chip_menu = None;
        if let Some(choice) = select(self)
            && let Some(&picked) = StateFilter::CHOICES.get(at)
        {
            *choice = picked;
            self.spawn_search(cx);
        }
        cx.notify();
    }

    /// Lets identified listings into an unidentified item's search, or leaves them out again
    /// (`identification`); takes effect with the next search.
    pub fn toggle_identification(&mut self, cx: &mut Context<Self>) {
        if let Some(choice) = &mut self.identification {
            choice.on = !choice.on;
            cx.notify();
        }
    }

    /// Searches at once at the rarity the player picked from the rarity select
    /// (`RarityChoice::choices`, by index).
    pub fn choose_rarity(&mut self, at: usize, cx: &mut Context<Self>) {
        self.chip_menu = None;
        if let Some(choice) = &mut self.rarity
            && let Some(&picked) = choice.choices.get(at)
        {
            choice.current = picked;
            self.spawn_search(cx);
        }
        cx.notify();
    }

    /// Steps the player's mark on a waystone modifier (by its trade stat id) through none,
    /// danger, warning and wanted, and saves it at once: marks outlive the check.
    pub fn cycle_waystone_mark(&mut self, stat_id: &str, cx: &mut Context<Self>) {
        let marks = &mut self.settings.waystone_marks;
        match WaystoneMark::next(marks.get(stat_id).copied()) {
            Some(mark) => {
                marks.insert(stat_id.to_owned(), mark);
            }
            None => {
                marks.remove(stat_id);
            }
        }
        self.save_settings(cx);
        cx.notify();
    }

    /// Steps the listing status through the choices the panel offers and re-searches with it.
    pub fn cycle_listing_status(&mut self, cx: &mut Context<Self>) {
        self.listing_status = match self.listing_status {
            ListingStatus::Available => ListingStatus::Securable,
            ListingStatus::Securable => ListingStatus::Online,
            ListingStatus::Online => ListingStatus::Any,
            ListingStatus::Any | ListingStatus::OnlineLeague => ListingStatus::Available,
        };
        self.spawn_search(cx);
        cx.notify();
    }

    /// Steps the price currency through EE2's choices and re-searches with it: any, exalted or
    /// divine (EE2's answer to prices fixed in rare currency) first, then each alone.
    pub fn cycle_price_currency(&mut self, cx: &mut Context<Self>) {
        self.set_price_currency(
            match self.price_currency {
                PriceCurrency::Any => PriceCurrency::ExaltedOrDivine,
                PriceCurrency::ExaltedOrDivine => PriceCurrency::Exalted,
                PriceCurrency::Exalted => PriceCurrency::Divine,
                PriceCurrency::Divine => PriceCurrency::Chaos,
                PriceCurrency::Chaos => PriceCurrency::Any,
            },
            cx,
        );
    }

    /// Searches again with prices only in `currency`.
    pub fn set_price_currency(&mut self, currency: PriceCurrency, cx: &mut Context<Self>) {
        self.price_currency = currency;
        self.spawn_search(cx);
        cx.notify();
    }

    /// A bound input was clicked into: its next keystroke replaces the value.
    pub fn begin_bound_edit(&mut self, row: usize, is_min: bool, cx: &mut Context<Self>) {
        if let Some(ui) = self.filter_ui.get_mut(row) {
            if is_min {
                ui.min_fresh = true;
            } else {
                ui.max_fresh = true;
            }
            cx.notify();
        }
    }

    /// The bound boxes lost the keyboard -- a press outside the focused box, or the panel losing
    /// the keyboard to the game: no value shows as selected any more, as in any field left.
    pub fn end_bound_edit(&mut self, cx: &mut Context<Self>) {
        for ui in &mut self.filter_ui {
            ui.min_fresh = false;
            ui.max_fresh = false;
        }
        cx.notify();
    }

    /// Edits filter `row`'s min (`is_min`) or max box with a keystroke (`bound_input::type_key`);
    /// `enter` re-searches.
    pub fn handle_filter_key(
        &mut self,
        row: usize,
        is_min: bool,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "enter" {
            self.spawn_search(cx);
            cx.notify();
            return;
        }
        let Some(ui) = self.filter_ui.get_mut(row) else {
            return;
        };
        let (text, fresh) = if is_min {
            (&mut ui.min_text, &mut ui.min_fresh)
        } else {
            (&mut ui.max_text, &mut ui.max_fresh)
        };
        if bound_input::type_key(text, fresh, key) {
            cx.notify();
        }
    }

    /// Writes every row's min/max input into its roll, so a search always runs with what the
    /// inputs show -- whether it was started by Enter, the Search plate or the sellers and price
    /// selects.
    fn commit_bound_inputs(&mut self) {
        for (filter, ui) in self.filters.iter_mut().zip(&mut self.filter_ui) {
            let Some(roll) = filter.roll.as_mut() else {
                continue;
            };
            // An empty or unparsable bound leaves that side of the search open.
            roll.min = ui.min_text.parse::<f64>().ok();
            roll.max = ui.max_text.parse::<f64>().ok();
            // Re-format from what was committed, so the inputs never show stale/invalid text.
            let format = |bound: Option<f64>| {
                bound
                    .map(|value| bound_input::format(value, roll.dp))
                    .unwrap_or_default()
            };
            ui.min_text = format(roll.min);
            ui.max_text = format(roll.max);
            ui.min_fresh = false;
            ui.max_fresh = false;
        }
    }

    /// The Search button's click handler.
    pub fn trigger_search(&mut self, cx: &mut Context<Self>) {
        self.spawn_search(cx);
    }

    /// Searches the trade site's listings of an exchange item the market doesn't price: what the
    /// panel's "Лоты на площадке" asks for after poe2scout's price (`SearchState::Scouted`).
    pub fn search_listings(&mut self, cx: &mut Context<Self>) {
        self.listings_wanted = true;
        self.spawn_search(cx);
    }

    /// Opens or closes the profile select's menu.
    pub fn set_profile_menu(&mut self, open: bool, cx: &mut Context<Self>) {
        self.profile_menu = open;
        cx.notify();
    }

    /// Opens a chip-row select's menu, or closes it (`None`).
    pub fn set_chip_menu(&mut self, menu: Option<ChipMenu>, cx: &mut Context<Self>) {
        self.chip_menu = menu;
        cx.notify();
    }

    /// Searches at once among the unidentified listings of the unique the player picked: from the
    /// unique select, or from the question the art left open (`Recognition::Asking`).
    pub fn choose_unique(&mut self, at: usize, cx: &mut Context<Self>) {
        self.chip_menu = None;
        let picked = self.unique.as_mut().and_then(|choice| {
            let name = choice.names.get(at)?.clone();
            choice.picked = Some(at);
            choice.recognition = Recognition::Picked;
            Some(name)
        });
        if let Some(name) = picked {
            log::info!("unique art: the player picked {name}");
            self.spawn_search(cx);
        }
        cx.notify();
    }

    /// The player's yes to the question the art left open: the likeliest unique it named.
    pub fn confirm_unique(&mut self, cx: &mut Context<Self>) {
        let likeliest = match self.unique.as_ref().map(|choice| &choice.recognition) {
            Some(Recognition::Asking(order)) => order.first().copied(),
            _ => None,
        };
        if let Some(at) = likeliest {
            self.choose_unique(at, cx);
        }
    }

    /// Sets the item's search up the way `profile` does and searches it, once: the player's pick
    /// from the profile select's menu, or the «Широкий −10 %» button after nothing matched. Broad
    /// keeps the rows the player checked and lowers their minimums from the rolls
    /// (`stat_filters::apply_profile`, PoE Overlay II's `copySelectedFromPrevious`); every other
    /// profile checks its own rows, built afresh as the item opens with it
    /// (`stat_filters::build_filters`). The search goes by the item's base type where the profile
    /// says so (`SearchProfile::searches_base_type`) and by the item's own scope otherwise, as
    /// PoE Overlay II's `includeTypeLine` goes with Crafting Base alone.
    pub fn choose_profile(&mut self, profile: stat_filters::SearchProfile, cx: &mut Context<Self>) {
        self.profile_menu = false;
        let Some(item) = self.item.as_ref().filter(|_| self.profile.is_some()) else {
            cx.notify();
            return;
        };
        if profile == stat_filters::SearchProfile::Broad {
            stat_filters::apply_profile(&mut self.filters, profile);
        } else {
            self.filters = stat_filters::build_filters(
                item,
                profile,
                &self.catalog(self.site).stats,
                search_session(cx),
            );
        }
        self.filter_ui = self
            .filters
            .iter()
            .map(|filter| FilterRowUi::new(cx, filter))
            .collect();
        self.roll_drag = None;
        if let Some(choice) = &mut self.scope {
            // An item whose own scope is its base type keeps it whatever the profile.
            choice.switched_on = profile.searches_base_type() && choice.default.base_type.is_none();
        }
        self.profile = Some(profile);
        self.spawn_search(cx);
        cx.notify();
    }

    /// Searches once more after nothing matched, for listings with all the checked stat rows but
    /// one (`trade_client::one_fewer_match`): the «Совпадение N из M» button.
    pub fn search_one_fewer(&mut self, cx: &mut Context<Self>) {
        self.one_fewer_next = true;
        self.spawn_search(cx);
    }

    /// Searches again among sellers in person too, for this item only, the nothing-found
    /// panel's button (`ListingStatus::widened`): an instant-buyout search that found nothing
    /// may still have listings for buyout or in person (player report #26).
    pub fn search_in_person_too(&mut self, cx: &mut Context<Self>) {
        self.listing_status = self.listing_status.widened().unwrap_or(self.listing_status);
        self.spawn_search(cx);
        cx.notify();
    }

    /// Builds the item's rows again as a signed-out search does (`stat_filters::Session`), in the
    /// same profile: the mods the sums added up are rows of their own then, picked on their
    /// scores. Whether there were rows to build: an item searched by its exact type or priced by
    /// the exchange has none a profile sets up.
    fn build_without_sums(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(item), Some(profile)) = (self.item.as_ref(), self.profile) else {
            return false;
        };
        self.filters = stat_filters::build_filters(
            item,
            profile,
            &self.catalog(self.site).stats,
            stat_filters::Session::Anonymous,
        );
        self.filter_ui = self
            .filters
            .iter()
            .map(|filter| FilterRowUi::new(cx, filter))
            .collect();
        self.roll_drag = None;
        true
    }

    /// The «Искать без сумм» button after the site refused a weighted sum: the rows built again
    /// without sums (`build_without_sums`), searched once.
    pub fn search_without_sums(&mut self, cx: &mut Context<Self>) {
        if self.build_without_sums(cx) {
            self.spawn_search(cx);
            cx.notify();
        }
    }

    /// Sets the minimum of every checked row whose tier the tier table knows to the bottom of
    /// that tier (`roll_slider::tier_minimum`): the «минимум тира» button. Like a typed bound, it
    /// takes effect with the next search.
    pub fn set_tier_minimums(&mut self, cx: &mut Context<Self>) {
        for (filter, ui) in self.filters.iter().zip(&mut self.filter_ui) {
            let Some(roll) = filter.roll.as_ref().filter(|_| filter.enabled) else {
                continue;
            };
            if let Some(floor) = roll_slider::tier_minimum(filter) {
                ui.min_text = bound_input::format(floor, roll.dp);
            }
        }
        cx.notify();
    }

    /// Whether «минимум тира» has a checked row to set.
    pub fn has_tier_minimums(&self) -> bool {
        self.filters
            .iter()
            .any(|filter| filter.enabled && roll_slider::tier_minimum(filter).is_some())
    }

    /// The player pressed row `row`'s roll slider at `fraction` of its track: the handle jumps
    /// there and follows the mouse until the button is released (`slide_roll`, `end_roll_drag`).
    pub fn begin_roll_drag(&mut self, row: usize, fraction: f64, cx: &mut Context<Self>) {
        self.roll_drag = Some(row);
        self.slide_roll(row, fraction, cx);
    }

    /// Puts row `row`'s slider handle at `fraction` of its track: the row's minimum box -- its
    /// maximum box where a lower roll is better -- takes the roll there
    /// (`roll_slider::Slider::value_at`). Like a typed bound, it takes effect with the next search.
    pub fn slide_roll(&mut self, row: usize, fraction: f64, cx: &mut Context<Self>) {
        let (Some(filter), Some(ui)) = (self.filters.get(row), self.filter_ui.get_mut(row)) else {
            return;
        };
        let (Some(slider), Some(roll)) = (Slider::of(filter), filter.roll.as_ref()) else {
            return;
        };
        let text = bound_input::format(slider.value_at(fraction), roll.dp);
        let bound = match slider.handle {
            Handle::Min => &mut ui.min_text,
            Handle::Max => &mut ui.max_text,
        };
        if *bound != text {
            *bound = text;
            cx.notify();
        }
    }

    /// The slider's mouse button was released: the handle stays where it is.
    pub fn end_roll_drag(&mut self, cx: &mut Context<Self>) {
        if self.roll_drag.take().is_some() {
            cx.notify();
        }
    }

    /// Shows the panel for a check at `placement` -- the rect and side
    /// `game_window::panel_at_cursor` gave; `None` keeps the last ones -- and plays its appearance
    /// again (`ui::panel`).
    fn show_panel(&mut self, placement: Option<(PhysicalRect, PanelSide)>) {
        self.visible = true;
        self.appearances += 1;
        self.panel_drag = None;
        if let Some((rect, side)) = placement {
            self.placement = Some(rect);
            self.panel_side = Some(side);
        }
    }

    /// Whether the player is dragging the panel by its title bar.
    pub fn dragging_panel(&self) -> bool {
        self.panel_drag.is_some()
    }

    /// The player pressed the title bar's empty part: the panel follows the pointer sideways, kept
    /// on the game's monitor (`overlay_layout::dragged`) and sticking to the inventory or the stash
    /// when it comes near (`overlay_layout::stuck`), until the button is released -- and its side
    /// keeps the place (`drag_panel`). The pointer is polled rather than followed through mouse
    /// moves: the game keeps the foreground, so the panel can't capture the mouse, and the moves
    /// stop reaching it the moment the pointer outruns it. Nothing here activates the panel: the
    /// game keeps the keyboard throughout.
    pub fn begin_panel_drag(&mut self, cx: &mut Context<Self>) {
        let (Some(start), Some(side)) = (self.placement, self.panel_side) else {
            return;
        };
        let (Some(cursor_x), Some(screen)) = (game_window::cursor_x(), GameScreen::at_cursor())
        else {
            return;
        };
        // A press while a drag's loop still runs -- a quick second press before it saw the
        // release -- starts over from here in the same loop.
        let running = self.panel_drag.is_some();
        self.panel_drag = Some(PanelDrag {
            cursor_x,
            start,
            side,
            screen,
        });
        cx.notify();
        if running {
            return;
        }
        cx.spawn(async move |view, cx| {
            let mut dragging = true;
            while dragging {
                cx.background_executor().timer(PANEL_DRAG_POLL).await;
                let held = game_window::primary_button_down();
                let cursor_x = game_window::cursor_x();
                dragging = view
                    .update(cx, |state, cx| state.drag_panel(cursor_x, held, cx))
                    .unwrap_or(false);
            }
        })
        .detach();
    }

    /// One look at the pointer during a drag: the panel at its x -- then, the button released, the
    /// drag's end, where the side keeps how far from its side panel the panel was left. `false`
    /// once the drag is over or called off (the panel closed; a double-click sent it back).
    fn drag_panel(&mut self, cursor_x: Option<i32>, held: bool, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.panel_drag else {
            return false;
        };
        if !self.visible {
            self.panel_drag = None;
            return false;
        }
        if let Some(cursor_x) = cursor_x {
            let GameScreen {
                game,
                monitor,
                dpi_scale,
            } = drag.screen;
            let reach = (PANEL_STICK_REACH * dpi_scale).round() as i32;
            let rect = overlay_layout::stuck(
                overlay_layout::dragged(drag.start, cursor_x - drag.cursor_x, monitor),
                drag.side,
                game,
                reach,
            );
            if self.placement != Some(rect) {
                self.placement = Some(rect);
                cx.notify();
            }
        }
        if held {
            return true;
        }
        self.panel_drag = None;
        cx.notify();
        if let Some(rect) = self.placement.filter(|rect| rect.x != drag.start.x) {
            let positions = &mut self.settings.panel_positions;
            positions.remember(drag.side, drag.screen.game, rect);
            if positions.place(drag.side).is_some() {
                log::info!(
                    "the price panel was dragged to x {} on the {:?} side",
                    rect.x,
                    drag.side
                );
            } else {
                log::info!(
                    "the price panel was dragged back against the {:?} side panel",
                    drag.side
                );
            }
            self.save_settings(cx);
        }
        false
    }

    /// A double-click on the title bar: the panel goes back to EE2's placement on its side, where
    /// the next checks on that side open too.
    pub fn reset_panel_position(&mut self, cx: &mut Context<Self>) {
        self.panel_drag = None;
        let Some(side) = self.panel_side else {
            return;
        };
        let kept = self.settings.panel_positions;
        self.settings.panel_positions.forget(side);
        if let Some(rect) = game_window::automatic_panel_rect(side, self.settings.ui_scale) {
            self.placement = Some(rect);
        }
        log::info!("the price panel went back to its own place on the {side:?} side");
        if self.settings.panel_positions != kept {
            self.save_settings(cx);
        }
        cx.notify();
    }

    /// What closes the panel from outside it, by Esc or -- with `Settings::close_on_click_outside`
    /// on -- by a click in the game outside it (`click_away`): an open menu, the league's, the
    /// profile's or a chip's, closes first, the panel with the next press or click.
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.league_menu || self.profile_menu || self.chip_menu.is_some() {
            self.league_menu = false;
            self.profile_menu = false;
            self.chip_menu = None;
            cx.notify();
        } else if self.visible {
            self.visible = false;
            cx.notify();
        }
    }

    /// The player went to another program: the panel closes, an open menu with it -- always on top,
    /// it would stay over whatever they went to, and Esc is that program's to take (report #27).
    /// Not while the tour is under way: to it a closed panel means the player is done with the
    /// panel's stops. Nor while the sign-in window is up: the panel is on top of nothing then
    /// (`login::make_way`), and a player off to their mail for the site's code comes back to it.
    fn leave_game(&mut self, cx: &mut Context<Self>) {
        if !self.visible || tour::under_way(cx) || login::is_open(cx) {
            return;
        }
        self.league_menu = false;
        self.profile_menu = false;
        self.chip_menu = None;
        self.visible = false;
        log::info!("the price panel closed: another program is in front");
        cx.notify();
    }

    /// Starts the watch for a click in the game outside the panel, when the panel is shown with
    /// `Settings::close_on_click_outside` on and no watch runs yet: a loop that looks at the
    /// primary button every `CLICK_AWAY_POLL` and hands each press to `click_away`, which ends it
    /// once the panel is hidden or the setting off. The game keeps the foreground and the mouse,
    /// so the button is polled rather than hooked, as a drag of the panel is
    /// (`begin_panel_drag`), and the click itself reaches the game untouched. A button already
    /// held when the watch starts is no press: the player was holding it as the panel opened.
    /// Called on every change of the app (`register_hotkeys`), so it only looks at flags and never
    /// notifies.
    pub fn sync_click_away(&mut self, cx: &mut Context<Self>) {
        let wanted = self.visible && self.settings.close_on_click_outside;
        if !wanted || self.click_away_watch {
            return;
        }
        self.click_away_watch = true;
        cx.spawn(async move |view, cx| {
            let mut was_down = game_window::primary_button_down();
            loop {
                cx.background_executor().timer(CLICK_AWAY_POLL).await;
                let down = game_window::primary_button_down();
                let pressed = down && !was_down;
                was_down = down;
                // Where the pointer and the game stand matters only at a press.
                let press = if pressed {
                    game_window::cursor_pos().zip(
                        game_window::game_window().and_then(game_window::client_rect_on_screen),
                    )
                } else {
                    None
                };
                let watching = view
                    .update(cx, |state, cx| state.click_away(press, cx))
                    .unwrap_or(false);
                if !watching {
                    break;
                }
            }
        })
        .detach();
    }

    /// One look at the mouse during the watch (`sync_click_away`): `press` is the primary button
    /// going down since the last look, with the pointer's place and the game's client area at that
    /// moment -- `None` for no press, or where either is unknown. A press on the game outside the
    /// panel (`overlay_layout::clicks_away`) dismisses it; never while the tour is under way,
    /// whose cards stand on that ground, or the sign-in window up, where the press may be; and
    /// never without a place for the panel, since nothing is outside what has none. `false` once there is nothing left to watch -- the panel hidden,
    /// the setting turned off -- which ends the watch until `sync_click_away` starts it again.
    fn click_away(
        &mut self,
        press: Option<((i32, i32), PhysicalRect)>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !(self.visible && self.settings.close_on_click_outside) {
            self.click_away_watch = false;
            return false;
        }
        if let Some((cursor, game)) = press
            && let Some(panel) = self.placement
            && overlay_layout::clicks_away(cursor, panel, game)
            && !tour::under_way(cx)
            && !login::is_open(cx)
        {
            self.dismiss(cx);
        }
        true
    }

    fn spawn_search(&mut self, cx: &mut Context<Self>) {
        self.commit_bound_inputs();
        cx.spawn(async move |weak, cx| {
            if let Some(view) = weak.upgrade() {
                run_search(&view, cx).await;
            }
        })
        .detach();
    }
}

impl PriceCheckApp {
    /// Which unique the unidentified unique item is, once that's known: told by its art, picked by
    /// the player, or the only one of its base. In the trade site's language.
    pub fn told_unique(&self) -> Option<&str> {
        match &self.unique {
            Some(choice) => choice.picked_name(),
            None => self.only_unique.as_deref(),
        }
    }

    fn catalog(&self, site: TradeSite) -> &SiteCatalog {
        match site {
            TradeSite::International => &self.international,
            TradeSite::Russian => &self.russian,
        }
    }

    /// Puts the whisper of the listing `id` on the clipboard for the game's chat and marks its row
    /// for a moment: copying, not sending -- the player sends it themselves, one action per
    /// keypress as the game's rules ask of tools.
    pub fn copy_whisper(&mut self, id: &str, whisper: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(whisper));
        usage::count(UsageCount::CopyWhisper);
        let copied = (self.search_generation, id.to_owned());
        self.copied_whisper = Some(copied.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WHISPER_COPIED_SHOWN).await;
            this.update(cx, |state, cx| {
                if state.copied_whisper.as_ref() == Some(&copied) {
                    state.copied_whisper = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Whether the listing `id` among those shown now just had its whisper copied.
    pub fn whisper_copied(&self, id: &str) -> bool {
        self.copied_whisper
            .as_ref()
            .is_some_and(|(generation, copied)| {
                *generation == self.search_generation && copied == id
            })
    }

    /// How far the press of the action of the listing `id` has come, among the listings shown now;
    /// `None` if it wasn't pressed.
    pub fn listing_action_state(&self, id: &str) -> Option<&ActionState> {
        self.listing_actions
            .iter()
            .find(|(pressed, _)| pressed == id)
            .map(|(_, state)| state)
    }

    fn set_listing_action_state(&mut self, id: &str, state: ActionState) {
        match self
            .listing_actions
            .iter_mut()
            .find(|(pressed, _)| pressed == id)
        {
            Some((_, old)) => *old = state,
            None => self.listing_actions.push((id.to_owned(), state)),
        }
    }

    /// Presses the trade site's own button on the listing `id` among those shown now
    /// (`ListingRow::action`) for the signed-in player: "Travel to Hideout", which has the site
    /// take the character to the seller's hideout, or "Direct Whisper", which has it send the
    /// seller the whisper. One request per press, never repeated by itself; after a travel "in
    /// demand" the next press goes anyway, as the site's own "Teleport anyway?" does. A missing
    /// session, a lapsed token or the whisper family's rate limit stop a press before anything is
    /// sent. A refused session has the account page asked again (`session::check`), which takes
    /// the buttons away if it's gone.
    pub fn press_listing_action(&mut self, id: &str, cx: &mut Context<Self>) {
        let SearchState::Matched { rows, .. } = &self.search else {
            return;
        };
        let Some(action) = rows
            .iter()
            .find(|row| row.id == id)
            .and_then(|row| row.action.clone())
        else {
            return;
        };
        let previous = self.listing_action_state(id).cloned();
        if previous.as_ref().is_some_and(|state| !state.pressable()) {
            return;
        }
        // A press the site's button answers, or says why it can't: the player used the button.
        usage::count(UsageCount::TradeButton);
        let anyway = previous == Some(ActionState::Answered(Outcome::InDemand));
        let stopped = if signed_out(cx) {
            Some(ActionState::Answered(Outcome::SignedOut))
        } else if action.lapsed() {
            Some(ActionState::Lapsed)
        } else {
            self.budget
                .limiter(Endpoint::Whisper)
                .required_wait()
                .map(|wait| {
                    let secs = wait.as_secs_f64().ceil() as u64;
                    ActionState::Answered(Outcome::RateLimited(Some(secs)))
                })
        };
        if let Some(state) = stopped {
            log::info!("trade site {:?} not sent: {state:?}", action.kind);
            self.set_listing_action_state(id, state);
            cx.notify();
            return;
        }
        self.set_listing_action_state(id, ActionState::Sending);
        cx.notify();
        let generation = self.search_generation;
        let client = self.http_client.clone();
        let site = self.site;
        let mut limiter = self.budget.spend(Endpoint::Whisper);
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = whisper::send(
                &client,
                site,
                action.kind,
                &action.token,
                anyway,
                &mut limiter,
            )
            .await;
            let outcome = Outcome::of(action.kind, anyway, &answer);
            // No token, seller or account in the log: the diagnostics report sends it along.
            let pressed = format!(
                "trade site {:?}{}",
                action.kind,
                if anyway { " (anyway)" } else { "" }
            );
            match &answer {
                Ok(Answer::Done) => log::info!("{pressed}: done"),
                Ok(Answer::NotDone(body)) => {
                    log::warn!("{pressed}: not done -> {outcome:?}; the site said {body}")
                }
                Err(err) => log::warn!("{pressed} -> {outcome:?}: {err:#}"),
            }
            this.update(cx, |state, cx| {
                state.budget.learn(Endpoint::Whisper, &limiter);
                if outcome == Outcome::SignedOut {
                    crate::session::check(cx);
                }
                if state.search_generation == generation {
                    state.set_listing_action_state(&id, ActionState::Answered(outcome));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Sorts the table by the header of `column` the player clicked (`ResultsSort::clicked`): the
    /// column's own first direction, or the other way round for a click on the column it's sorted
    /// by. The same listings in another order: no request goes out.
    pub fn sort_results_by(&mut self, column: SortColumn, cx: &mut Context<Self>) {
        self.results_sort = self.results_sort.clicked(column);
        self.sort_shown();
        cx.notify();
    }

    /// The order the table shows `rows` in, for the sort chosen (`results_sort`): by what each
    /// price is worth at the exchange market's rates, which is the site's order wherever there is
    /// no market yet (`results_sort::display_order`).
    fn display_order(&self, rows: &[ListingRow]) -> Vec<usize> {
        let keys: Vec<RowKeys<'_>> = rows.iter().map(ListingRow::keys).collect();
        let market = self.market();
        results_sort::display_order(&keys, self.results_sort, |currency| {
            market?.value_in_divines(currency)
        })
    }

    /// Puts the listings shown now in the order the sort chosen asks for, by the market as it is
    /// now: after a click on a header.
    fn sort_shown(&mut self) {
        let SearchState::Matched { rows, .. } = &self.search else {
            return;
        };
        let sorted = self.display_order(rows);
        let with_market = self.market.is_some();
        if let SearchState::Matched {
            order, by_market, ..
        } = &mut self.search
        {
            *order = sorted;
            *by_market = with_market;
        }
    }

    /// The exchange market arrived: listings that came before it, shown in an order worked out
    /// without it -- the site's, for a sort by price -- are sorted by it now. Once: a later refresh
    /// of the market leaves the rows where they are, under a pointer that may be on one.
    fn sort_for_market(&mut self) {
        if matches!(
            self.search,
            SearchState::Matched {
                by_market: false,
                ..
            }
        ) {
            self.sort_shown();
        }
    }

    /// Icon URL of a currency (or any exchange-tradable static item) by its trade id, from the
    /// displayed item's site catalog.
    pub fn currency_icon(&self, id: &str) -> Option<&str> {
        self.catalog(self.site).currency(id)?.icon_url.as_deref()
    }

    /// The league's exchange market, once loaded.
    pub fn market(&self) -> Option<&Market> {
        self.market.as_ref().map(|(market, _)| market.as_ref())
    }

    /// Whether a week that poe2scout doesn't tell is on its way (`load_week`).
    pub fn week_loading(&self) -> bool {
        self.week_loading.is_some()
    }

    /// A currency's (or other exchange item's) name on the displayed item's site, by trade id.
    pub fn currency_name(&self, id: &str) -> Option<&str> {
        self.catalog(self.site)
            .currency(id)
            .map(|currency| currency.display_name.as_str())
    }
}

/// Loads (or fetches) one site's catalogs (see `SiteCatalog`), cached per site for
/// `CATALOG_MAX_AGE` -- its league list for `LEAGUES_MAX_AGE`; a failed fetch falls back on the
/// cache, however old.
async fn load_site_catalog(
    client: &Arc<dyn HttpClient>,
    cache_dir: &std::path::Path,
    site: TradeSite,
) -> Result<SiteCatalog> {
    let (suffix, site_name) = match site {
        TradeSite::International => ("", "www"),
        TradeSite::Russian => ("-ru", "ru"),
    };
    let max_age = CATALOG_MAX_AGE;
    let stats = trade_client::cache::load_or_fetch(
        &cache_dir.join(format!("stat-catalog{suffix}.json")),
        max_age,
        trade_client::catalog::fetch_stat_catalog(client, site),
    )
    .await
    .with_context(|| format!("loading {site_name} stat catalog"))?;
    let currencies = trade_client::cache::load_or_fetch(
        &cache_dir.join(format!("static-items{suffix}.json")),
        max_age,
        trade_client::catalog::fetch_static_currencies(client, site),
    )
    .await
    .with_context(|| format!("loading {site_name} static item list"))?;
    // The cache keeps the site's own list: a newer table (`data_pack`) completes it anew.
    let currencies = trade_client::cx::with_unlisted(currencies, site, item_refs::exchange_picture);
    // The list keeps each unique's name since 0.1.12 (`ItemTypeEntry::unique`), under a new name:
    // the old one, `item-types[-ru].json`, has none and goes.
    let _ = std::fs::remove_file(cache_dir.join(format!("item-types{suffix}.json")));
    let item_types = trade_client::cache::load_or_fetch(
        &cache_dir.join(format!("items{suffix}.json")),
        max_age,
        trade_client::catalog::fetch_item_types(client, site),
    )
    .await
    .with_context(|| format!("loading {site_name} item list"))?;
    let leagues = trade_client::cache::load_or_fetch(
        &cache_dir.join(format!("leagues{suffix}.json")),
        LEAGUES_MAX_AGE,
        trade_client::leagues(client, site),
    )
    .await
    .with_context(|| format!("loading {site_name} league list"))?;
    let mut currency_at = HashMap::with_capacity(currencies.len());
    for (at, currency) in currencies.iter().enumerate() {
        currency_at.entry(currency.id.clone()).or_insert(at);
    }
    Ok(SiteCatalog {
        stats: IndexedCatalog::new(stats),
        currencies,
        currency_at,
        item_types,
        leagues,
    })
}

/// Both supported sites' catalogs, leagues included -- the item's language isn't known until the
/// first check, and the player can switch client language at any time. All of it is cached, so an
/// app started without a network has it all.
async fn bootstrap_catalogs(client: &Arc<dyn HttpClient>) -> Result<(SiteCatalog, SiteCatalog)> {
    let cache_dir = paths::cache_dir();
    let international = load_site_catalog(client, &cache_dir, TradeSite::International).await?;
    let russian = load_site_catalog(client, &cache_dir, TradeSite::Russian).await?;
    ensure!(
        !international.leagues.is_empty(),
        "the league list is empty"
    );
    Ok((international, russian))
}

/// The league's exchange market, asked for again once `MARKET_MAX_AGE` old (`fetch_market` keeps
/// GGG's hours and poe2scout's copy, so a reload downloads at most GGG's newest hour). The reload
/// runs on the background executor: an hour of the exchange's record is over 4 MB of JSON to
/// parse and write to disk, and the UI thread draws the panel meanwhile.
async fn current_market(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    client: &Arc<dyn HttpClient>,
    league: &str,
) -> Result<Arc<Market>> {
    let (cached, market_league) = view.read_with(cx, |state, _| {
        let cached = state
            .market
            .as_ref()
            .filter(|(_, loaded_at)| loaded_at.elapsed() < MARKET_MAX_AGE)
            .map(|(market, _)| Arc::clone(market));
        let market_league =
            league_chip::market_league(league, &state.leagues, state.league_lookup.leagues())
                .to_owned();
        (cached, market_league)
    });
    if let Some(market) = cached {
        return Ok(market);
    }
    let client = Arc::clone(client);
    let market = cx
        .background_executor()
        .spawn(async move {
            trade_client::cx::fetch_market(&client, &market_league, &paths::cache_dir()).await
        })
        .await
        .context("loading the exchange market")?;
    let market = Arc::new(market);
    // A market that arrives after the player switched leagues is not this league's.
    view.update(cx, |state, cx| {
        if state.league == league {
            state.market = Some((Arc::clone(&market), Instant::now()));
            state.sort_for_market();
            cx.notify();
        }
    });
    Ok(market)
}

/// Completes the week of the exchange item the panel shows where poe2scout has none of it
/// (`Market::week_wanted`): the card shows its price meanwhile, and the week fills in as GGG's
/// days arrive (`trade_client::week`). They come for the whole league at once, so the next such
/// item has its week from the start; a check made while they do leaves it to the one under way.
async fn load_week(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    client: &Arc<dyn HttpClient>,
    league: &str,
) {
    let market_league = view.update(cx, |state, cx| {
        let SearchState::Market(price) = &state.search else {
            return None;
        };
        if state.league != league || !state.market()?.week_wanted(&price.id) {
            return None;
        }
        let market_league = state.market_league().to_owned();
        if state.week_loading.as_ref() == Some(&market_league) {
            return None;
        }
        state.week_loading = Some(market_league.clone());
        cx.notify();
        Some(market_league)
    });
    let Some(market_league) = market_league else {
        return;
    };
    let week = {
        let (client, league) = (Arc::clone(client), market_league.clone());
        cx.background_executor()
            .spawn(async move {
                trade_client::week::fetch_week(&client, &league, &paths::cache_dir()).await
            })
            .await
    };
    view.update(cx, |state, cx| {
        // Another league's by now: its own week is loading, or will be when it's needed.
        if state.week_loading.as_ref() != Some(&market_league) {
            return;
        }
        state.week_loading = None;
        if state.market_league() == market_league
            && let Some((market, _)) = &mut state.market
        {
            let market = Arc::make_mut(market);
            market.add_week(&week);
            if let SearchState::Market(shown) = &mut state.search
                && let Some(price) = market.price(&shown.id)
            {
                shown.change_7d = price.change_7d;
                shown.sparkline.clone_from(&price.sparkline);
            }
        }
        cx.notify();
    });
}

/// Has [`PriceCheckApp::market`] ready and no older than `MARKET_MAX_AGE`, as a price check does:
/// for the prices beside a remnant's book (`ui::remnant_prices`).
pub async fn load_market(view: &Entity<PriceCheckApp>, cx: &mut AsyncApp) -> Result<()> {
    let (client, league) = view.read_with(cx, |state, _| {
        (Arc::clone(&state.http_client), state.league.clone())
    });
    ensure!(!league.is_empty(), "the leagues aren't loaded yet");
    current_market(view, cx, &client, &league).await.map(drop)
}

/// What the skill gems a remnant gives are listed for in the league the market's prices are from
/// (`gem_prices::fetch`), for the same.
pub async fn load_gem_prices(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
) -> Result<Vec<GemPrice>> {
    let (client, league) = view.read_with(cx, |state, _| {
        let league = league_chip::market_league(
            &state.league,
            &state.leagues,
            state.league_lookup.leagues(),
        );
        (Arc::clone(&state.http_client), league.to_owned())
    });
    cx.background_executor()
        .spawn(async move { gem_prices::fetch(&client, &league, &paths::cache_dir()).await })
        .await
        .context("loading the gem prices")
}

/// The league's poe2scout prices of uniques, reloaded once `MARKET_MAX_AGE` old (`fetch_prices`
/// keeps its own half-hour disk cache) -- on the background executor, like the market.
async fn current_scout(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    client: &Arc<dyn HttpClient>,
    league: &str,
) -> Result<()> {
    let (fresh, market_league) = view.read_with(cx, |state, _| {
        let fresh = state
            .scout
            .as_ref()
            .is_some_and(|(_, loaded_at)| loaded_at.elapsed() < MARKET_MAX_AGE);
        let market_league =
            league_chip::market_league(league, &state.leagues, state.league_lookup.leagues())
                .to_owned();
        (fresh, market_league)
    });
    if fresh {
        return Ok(());
    }
    let client = Arc::clone(client);
    let prices = cx
        .background_executor()
        .spawn(async move {
            trade_client::scout::fetch_prices(&client, &market_league, &paths::cache_dir()).await
        })
        .await
        .context("loading poe2scout's prices")?;
    // Prices that arrive after the player switched leagues are not this league's.
    view.update(cx, |state, cx| {
        if state.league == league {
            state.scout = Some((prices, Instant::now()));
            cx.notify();
        }
    });
    Ok(())
}

/// Tells which of its base's uniques an unidentified unique is, by `look`, the screen around the
/// cursor at the moment of the check (`unique_art`), then searches for it -- or, when the art
/// doesn't tell, asks the player (`Recognition::Asking`) and searches nothing. A candidate's score
/// is its best art's (`item_refs::ItemRef::art_urls`: a unique drawn differently on its bases has
/// several), each art from the trade site's CDN once and from the disk cache after ([`art_at`]).
/// The verdict and every score go to the log.
async fn recognize_unique(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    look: Option<unique_art::Look>,
    check: u64,
) {
    let Some((client, names, base)) = view.read_with(cx, |state, _| {
        let names = state.unique.as_ref()?.names.clone();
        let base = state.item.as_ref()?.name.clone();
        Some((state.http_client.clone(), names, base))
    }) else {
        return;
    };
    let started = Instant::now();
    let scores: Vec<Option<f32>> = match look {
        Some(look) => {
            let names = names.clone();
            cx.background_executor()
                .spawn(async move {
                    // Every candidate's arts at once: only a base's first check waits on the CDN.
                    let arts = futures::future::join_all(names.iter().map(|name| {
                        let client = &client;
                        async move {
                            let urls: Vec<String> = item_refs::lookup(RefKind::Unique, name)
                                .into_iter()
                                .flat_map(|found| found.art_urls())
                                .collect();
                            let mut arts = Vec::with_capacity(urls.len());
                            for url in urls {
                                match art_at(client, &url).await {
                                    Ok(art) => arts.push(art),
                                    Err(err) => log::warn!("unique art: {name}: {err:#}"),
                                }
                            }
                            arts
                        }
                    }))
                    .await;
                    let look = look.scaled();
                    arts.iter()
                        .map(|arts| {
                            arts.iter()
                                .filter_map(unique_art::Reference::new)
                                .map(|reference| unique_art::score(&look, &reference))
                                .reduce(f32::max)
                        })
                        .collect::<Vec<Option<f32>>>()
                })
                .await
        }
        None => {
            log::warn!("unique art: no look at the game around the cursor");
            vec![None; names.len()]
        }
    };
    let verdict = unique_art::verdict(&scores);
    let order = unique_art::ranking(&scores);
    let listed: Vec<String> = order
        .iter()
        .map(|&at| match scores[at] {
            Some(score) => format!("{} {score:.2}", names[at]),
            None => format!("{} (no art)", names[at]),
        })
        .collect();
    log::info!(
        "unique art: {base} in {} ms: {} -> {}",
        started.elapsed().as_millis(),
        listed.join(", "),
        match verdict {
            unique_art::Verdict::Sure(at) => format!("{}, sure", names[at]),
            unique_art::Verdict::Unsure => "not sure, asking".to_owned(),
        }
    );
    view.update(cx, |state, cx| {
        // A newer check took the panel over, or the player picked one already.
        if state.check_generation != check {
            return;
        }
        let search = match state.unique.as_mut() {
            Some(choice) if choice.recognition == Recognition::Looking => match verdict {
                unique_art::Verdict::Sure(at) => {
                    choice.picked = Some(at);
                    choice.recognition = Recognition::Told;
                    true
                }
                unique_art::Verdict::Unsure => {
                    choice.recognition = Recognition::Asking(order);
                    false
                }
            },
            _ => return,
        };
        if search {
            state.spawn_search(cx);
        }
        cx.notify();
    });
}

/// The art at `url` (the trade site's CDN), from `paths::cache_dir()/unique-art`, or fetched once
/// and kept there.
async fn art_at(client: &Arc<dyn HttpClient>, url: &str) -> Result<image::RgbaImage> {
    // The URL's last two parts -- the art's hash and its file name -- name it in the cache.
    let mut parts = url.rsplit('/');
    let (Some(file), Some(hash)) = (parts.next(), parts.next()) else {
        bail!("{url} names no art");
    };
    let dir = paths::cache_dir().join("unique-art");
    let path = dir.join(format!("{hash}-{file}"));
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => {
            let mut response = client
                .get(url, http_client::AsyncBody::default(), true)
                .await
                .with_context(|| format!("GET {url}"))?;
            ensure!(
                response.status().is_success(),
                "GET {url}: {}",
                response.status()
            );
            let mut bytes = Vec::new();
            futures::AsyncReadExt::read_to_end(response.body_mut(), &mut bytes).await?;
            if let Err(err) = fs::create_dir_all(&dir).and_then(|()| fs::write(&path, &bytes)) {
                log::warn!("keeping {} failed: {err}", path.display());
            }
            bytes
        }
    };
    let art = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .with_context(|| format!("{url} is no PNG"))?;
    Ok(art.into_rgba8())
}

/// Whether there's no session to look the account's private leagues up with.
fn signed_out(cx: &App) -> bool {
    !crate::session::held(cx)
}

/// Opens the price-check `Entity`, immediately in `BootstrapState::Loading`, and spawns the task
/// that loads the catalogs and leagues (`PriceCheckApp::apply_bootstrap`) -- then again every
/// `CATALOG_REFRESH` while the app runs, and after a failed first load sooner
/// (`BOOTSTRAP_RETRY`).
pub fn create_app(
    cx: &mut App,
    http_client: Arc<dyn HttpClient>,
    settings: Settings,
) -> Entity<PriceCheckApp> {
    let view = cx.new(|_cx| PriceCheckApp::loading(http_client.clone(), settings));

    // The account's private leagues follow the session: looked up once the site accepts it or
    // couldn't be asked about it, forgotten once it's gone -- not while a check is under way. So
    // does a search the site took only made simpler, not at all, or not yet, from a player signed
    // out.
    let weak = view.downgrade();
    cx.observe_global::<SessionStatus>(move |cx| {
        let status = cx.try_global::<SessionStatus>();
        if matches!(status, Some(SessionStatus::Checking)) {
            return;
        }
        let signed_in = matches!(status, Some(SessionStatus::SignedIn { .. }));
        let _ = weak.update(cx, |app, cx| {
            app.refresh_private_leagues(false, cx);
            if signed_in {
                app.search_again_signed_in(cx);
            }
        });
    })
    .detach();

    let weak = view.downgrade();
    cx.spawn(async move |cx| {
        let mut failures = 0;
        loop {
            let result = bootstrap_catalogs(&http_client).await;
            let loaded = result.is_ok();
            let applied = weak.update(cx, |state, cx| {
                state.apply_bootstrap(result, cx);
                matches!(state.bootstrap, BootstrapState::Ready)
            });
            let Ok(ready) = applied else {
                return;
            };
            failures = if loaded { 0 } else { failures + 1 };
            let wait = if ready {
                CATALOG_REFRESH
            } else {
                BOOTSTRAP_RETRY[(failures - 1).min(BOOTSTRAP_RETRY.len() - 1)]
            };
            cx.background_executor().timer(wait).await;
        }
    })
    .detach();

    view
}

/// Sets up the price-check hotkey (the player's, `Ctrl+E` by default) and the Esc hook's thread,
/// then spawns the long-lived tasks that bridge them onto GPUI's executor: the hotkey follows
/// the foreground window (`PriceCheckApp::sync_hotkey_registration`), its presses run the
/// price-check pipeline, and Esc presses close the panel, as does going to another program
/// (`PriceCheckApp::leave_game`). Each task awaits a channel its OS callback feeds, so an idle app
/// does no work at all. Must be called from the thread `application().run` pumps the platform
/// message loop on (`global_hotkey`'s and the foreground hook's own requirement).
///
/// In the game the panel closes only on Esc (or its × button) by default, never on mouse movement
/// -- the player moves into it to use the filters -- and Esc is taken from the game only while the
/// panel is open: the keyboard hook is in only then, and while a quick action's hotkey is held
/// (`esc_hook`). A player who turns on `Settings::close_on_click_outside` also closes it with a
/// click in the game outside it, which the mouse is polled for (`PriceCheckApp::sync_click_away`)
/// rather than hooked: the click still reaches the game.
///
/// The tasks live as long as the app, so they hold only a `WeakEntity` and tolerate the window
/// having closed.
pub fn register_hotkeys(cx: &mut App, view: Entity<PriceCheckApp>) -> Result<()> {
    // Before anything is registered: `global_hotkey` settles on its channel for good with the
    // first event it delivers.
    let (press_tx, presses) = async_channel::unbounded();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state() == HotKeyState::Pressed {
            let _ = press_tx.try_send(event);
        }
    }));
    let manager = GlobalHotKeyManager::new().context("GlobalHotKeyManager::new failed")?;
    let esc_presses = esc_hook::install()?;
    let foreground_changes = game_window::watch_foreground()?;
    view.update(cx, |state, _| {
        state.hotkeys = Some(manager);
        state.sync_hotkey_registration(game_window::foreground());
    });

    let weak = view.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(mut foreground) = foreground_changes.recv().await {
            // Alt+Tab through several windows is a burst of changes: one sync, to where it ended.
            while let Ok(later) = foreground_changes.try_recv() {
                foreground = later;
            }
            let Some(view) = weak.upgrade() else {
                return;
            };
            view.update(cx, |state, _| state.sync_hotkey_registration(foreground));
            // Events can land out of step with where the foreground settles (a console window's
            // activation was seen reported after the game had already taken the foreground back),
            // so once things are quiet the actual foreground has the last word -- and alone closes
            // the panel, which such an event would take from a player still in the game.
            cx.background_executor().timer(FOREGROUND_SETTLE).await;
            if foreground_changes.is_empty() {
                let settled = game_window::foreground();
                view.update(cx, |state, cx| {
                    state.sync_hotkey_registration(settled);
                    if settled == Foreground::Other {
                        state.leave_game(cx);
                    }
                });
            }
        }
    })
    .detach();

    let weak = view.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(event) = presses.recv().await {
            let Some(view) = weak.upgrade() else {
                return;
            };
            let Some(pressed) = view.read_with(cx, |state, _| state.pressed(event.id())) else {
                continue;
            };
            view.update(cx, |state, _| state.hotkey_busy = true);
            match pressed {
                Pressed::PriceCheck => {
                    // Timed from here to its panel settling (`check_clock`).
                    check_clock::begin();
                    run_price_check(&view, cx).await;
                }
                Pressed::QuickAction(action) => {
                    run_quick_action(&view, action, cx).await;
                    // Presses that queued up meanwhile are dropped, as EE2's `restoreShortly`
                    // drops an action while the last one's clipboard is still out: a mashed key
                    // must not flood the chat -- the game disconnects for too many actions.
                    while presses.try_recv().is_ok() {}
                }
                Pressed::Regex(regex) => {
                    run_regex(&view, regex, cx).await;
                    while presses.try_recv().is_ok() {}
                }
            }
            // The clipboard is the player's again: a restart held for it may go.
            view.update(cx, |state, cx| {
                state.hotkey_busy = false;
                cx.notify();
            });
        }
    })
    .detach();

    // Esc is taken from the game exactly while the panel is shown, and the hook goes in with it --
    // but the sign-in window's Esc is the page's.
    let arm_esc = |view: &Entity<PriceCheckApp>, cx: &App| {
        esc_hook::set_armed(view.read(cx).visible && !login::is_open(cx));
    };
    cx.observe(&view, move |view, cx| arm_esc(&view, cx))
        .detach();
    let weak = view.downgrade();
    cx.observe_global::<Login>(move |cx| {
        let Some(view) = weak.upgrade() else {
            return;
        };
        arm_esc(&view, cx);
        // A sign-in that finished by itself, the player still in another program: the panel is on
        // top again, and goes as it would have when they left.
        cx.spawn(async move |cx| {
            cx.background_executor().timer(FOREGROUND_SETTLE).await;
            if game_window::foreground() == Foreground::Other {
                view.update(cx, |state, cx| state.leave_game(cx));
            }
        })
        .detach();
    })
    .detach();
    // With the setting on, the watch for a click outside the panel starts as the panel is shown.
    cx.observe(&view, |view, cx| {
        view.update(cx, |state, cx| state.sync_click_away(cx))
    })
    .detach();
    // Separate from the hotkey task, which stays busy through a check's clipboard poll: Esc must
    // close the panel the moment it's pressed.
    let weak = view.downgrade();
    cx.spawn(async move |cx| {
        while esc_presses.recv().await.is_ok() {
            let Some(view) = weak.upgrade() else {
                return;
            };
            view.update(cx, |state, cx| state.dismiss(cx));
        }
    })
    .detach();

    Ok(())
}

/// What a hotkey press is for (`PriceCheckApp::pressed`).
enum Pressed {
    PriceCheck,
    QuickAction(QuickAction),
    Regex(SavedRegex),
}

/// Types a quick action into the game (`game_chat`): its text through the clipboard, which gets
/// the player's own content back right after.
async fn run_quick_action(view: &Entity<PriceCheckApp>, action: QuickAction, cx: &mut AsyncApp) {
    let count = match action.kind {
        QuickActionKind::ChatCommand => UsageCount::QuickActionChat,
        QuickActionKind::StashSearch => UsageCount::QuickActionStashSearch,
    };
    type_into_game(view, action, "quick action", count, cx).await;
}

/// Types a saved regular expression into the game's stash search: the same text and the same
/// keys a quick action of the kind Stash types (Ctrl+F, the text, Enter), under the expression's
/// own key.
async fn run_regex(view: &Entity<PriceCheckApp>, regex: SavedRegex, cx: &mut AsyncApp) {
    let Some(hotkey) = regex.hotkey else {
        return;
    };
    let action = QuickAction {
        kind: QuickActionKind::StashSearch,
        text: regex.text,
        hotkey: Some(hotkey),
    };
    type_into_game(
        view,
        action,
        "regular expression",
        UsageCount::QuickActionRegex,
        cx,
    )
    .await;
}

/// Types `action` into the game: its text through the clipboard, which gets the player's own
/// content back right after. When it really typed, that is one more of `count`: the kind of
/// action it was, a regular expression's own.
async fn type_into_game(
    view: &Entity<PriceCheckApp>,
    action: QuickAction,
    what: &str,
    count: UsageCount,
    cx: &mut AsyncApp,
) {
    // The hotkey is held only while the game is in front, but a press can race the player's
    // switch to another program, and must not type there.
    if game_window::foreground() != Foreground::Game {
        return;
    }
    if keys_blocked(view, cx) {
        return;
    }
    let Some(hotkey) = action.hotkey else {
        return;
    };
    let mut held = vec![VIRTUAL_KEY(hotkey.key.virtual_key())];
    for (down, key) in [
        (hotkey.ctrl, VK_CONTROL),
        (hotkey.shift, VK_SHIFT),
        (hotkey.alt, VK_MENU),
    ] {
        if down {
            held.push(key);
        }
    }
    log::info!("{hotkey}: {what} ({:?})", action.kind);
    if game_chat::type_action(&action, &held, cx).await {
        usage::count(count);
    }
}

/// Whether Windows keeps this app's keys from the game -- it runs as administrator and this app
/// doesn't (`platform::elevation`) -- and if so, the panel says why: a copy combo or a quick
/// action's keys would vanish without a trace, the press doing nothing at all.
fn keys_blocked(view: &Entity<PriceCheckApp>, cx: &mut AsyncApp) -> bool {
    if !elevation::game_keys_blocked() {
        return false;
    }
    log::warn!(
        "the game runs as administrator and this app doesn't: its keys can't reach the game"
    );
    view.update(cx, |state, cx| {
        state.show_panel(game_window::panel_at_cursor(
            state.settings.ui_scale,
            &state.settings.panel_positions,
        ));
        state.league_menu = false;
        state.show_problem(Problem::GameElevated);
        cx.notify();
    });
    true
}

/// `Ctrl+E, F5` -- for the log and the diagnostics report.
fn hotkey_list(hotkeys: &[Hotkey]) -> String {
    if hotkeys.is_empty() {
        return "none".to_owned();
    }
    hotkeys
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The full pipeline for one hotkey trigger: synthesize the copy combo, poll the clipboard,
/// parse, build filters, and kick off the initial search. The panel then stays open until Esc,
/// its × button, the player going to another program or, if they turned that on, a click in the
/// game outside it (see `register_hotkeys`).
async fn run_price_check(view: &Entity<PriceCheckApp>, cx: &mut AsyncApp) {
    // A press that raced the foreground switch -- the player just went to another program: the
    // copy combo must not land there.
    if game_window::foreground() == Foreground::Other {
        return;
    }
    let ready = view.read_with(cx, |state, _| match state.bootstrap {
        BootstrapState::Ready => Some((
            state.advanced_mod_desc_key,
            state.settings.hotkey,
            state.settings.ui_scale,
            state.settings.panel_positions,
        )),
        _ => None,
    });
    let Some((mod_key, hotkey, ui_scale, positions)) = ready else {
        // Nothing to parse against yet: the panel says why (still loading, or the first load
        // failed), and a failed load is tried again at once.
        view.update(cx, |state, cx| {
            state.show_panel(game_window::panel_at_cursor(
                state.settings.ui_scale,
                &state.settings.panel_positions,
            ));
            if matches!(state.bootstrap, BootstrapState::Failed(_)) {
                state.retry_bootstrap(cx);
            }
            cx.notify();
        });
        return;
    };
    // A game run as administrator takes no keys from this app: no copy combo would reach it.
    if keys_blocked(view, cx) {
        return;
    }

    // Where the check happened, recorded before anything is synthesized -- EE2 reads the cursor
    // (`screen.getCursorScreenPoint()`) ahead of `pressKeysToCopyItemText` for the same reason.
    let placement = game_window::panel_at_cursor(ui_scale, &positions);
    // ...and where the cursor itself was: an unidentified unique is told by the art under it.
    let cursor = game_window::cursor_pos();

    // After the player clicked into the open panel, the panel -- not the game -- has keyboard
    // focus, and the copy combo would land in the panel. Hand focus back first.
    if game_window::reclaim_game_focus() {
        cx.background_executor()
            .timer(game_window::FOCUS_SWITCH_DELAY)
            .await;
    }

    // EE2's `keepModKeys` (leave the player's own Ctrl alone) only while Ctrl is still physically
    // held: a quick tap can release it before this runs, and the game copies nothing on a bare
    // Alt+C. The hotkey's own key is released first, and so is a held Shift: the game copies on
    // Ctrl+Alt+C, not with Shift added.
    let keep_mod_keys = ctrl_is_down();
    let mut release = vec![VIRTUAL_KEY(hotkey.key.virtual_key())];
    if hotkey.shift {
        release.push(VK_SHIFT);
    }
    // A stand-in build's item, when one is set: the game's copy of the item under the cursor
    // without asking the game (`stand_in`).
    #[cfg(feature = "stand-in")]
    let stand_in = crate::stand_in::item_text();
    #[cfg(not(feature = "stand-in"))]
    let stand_in: Option<String> = None;
    let clipboard_text = match stand_in {
        Some(text) => Some(text),
        None => {
            clipboard_poll::poll_item_clipboard(cx, move || {
                synth_input::send_copy_item_combo(mod_key, keep_mod_keys, &release)
            })
            .await
        }
    };
    // The player went to another program while the game copied: the panel would open over it.
    if game_window::foreground() == Foreground::Other {
        return;
    }

    let Some(text) = clipboard_text else {
        // Usually no item under the cursor: nothing to say, as in EE2 (its empty `.catch`). But a
        // copy combo another program holds swallows every check, and the player can't tell why
        // -- that one gets the panel.
        if synth_input::copy_combo_taken(mod_key) {
            let combo = synth_input::copy_combo_label(mod_key);
            log::warn!("no item text: another program holds {combo}");
            view.update(cx, |state, cx| {
                state.show_panel(placement);
                state.league_menu = false;
                state.show_problem(Problem::ComboTaken(combo));
                cx.notify();
            });
        }
        return;
    };
    // The player pressed the check over an item the game copied: one more check, however it parses.
    usage::count(UsageCount::PriceCheck);

    let parse_start = check_clock::now_thread();
    check_clock::with(|check| check.copied(parse_start));
    let (has_item, diagnosis) = view.update(cx, |state, cx| {
        state.show_panel(placement);
        state.league_menu = false;
        state.profile_menu = false;
        state.chip_menu = None;
        state.item_text = Some(text.clone());
        state.check_generation += 1;
        let parsed = match item_site(&text, state.settings.client_language.item_language()) {
            Some((language, site)) => {
                state.site = site;
                item_parser::parse_clipboard(&text, language, &state.catalog(site).stats)
            }
            None => Err(ParseError::UnknownLanguage),
        };
        let has_item = parsed.is_ok();
        let diagnosis = match &parsed {
            // A gamble offer is fully understood: there is just nothing to price.
            Err(ParseError::Unrevealed) => None,
            Err(_) => Some(UnparsedReason::Rejected),
            Ok(item) if has_unread_lines(item) => Some(UnparsedReason::UnreadLines),
            Ok(_) => None,
        };
        match parsed {
            Ok(item) => {
                let catalog = state.catalog(state.site);
                let mut route =
                    trade_client::route_search(&item, &catalog.currencies, &catalog.item_types);
                item_refs::word_for_site(&mut route, &catalog.item_types);
                let filtered = matches!(route, SearchRoute::Filtered { .. });
                let profile = stat_filters::SearchProfile::default_for(&item);
                // Rows only where the search sends them: an exact search goes by the item's type
                // alone and a market price by none, so a row there would search nothing -- as
                // report #23's item level row did on an Inscribed Ultimatum.
                let filters = if filtered {
                    stat_filters::build_filters(&item, profile, &catalog.stats, search_session(cx))
                } else {
                    Vec::new()
                };
                let scope = match &route {
                    SearchRoute::Filtered { scope } => {
                        trade_client::switched_scope(scope, &item, &catalog.item_types).map(
                            |switched| ScopeChoice {
                                default: scope.clone(),
                                switched,
                                switched_on: false,
                            },
                        )
                    }
                    _ => None,
                };
                // An unidentified unique: which of its base's uniques it is, where there are
                // several (`UniqueChoice`).
                let uniques: Vec<String> = match &route {
                    SearchRoute::Filtered { scope }
                        if item.rarity == Some(ItemRarity::Unique) && item.is_unidentified =>
                    {
                        scope
                            .base_type
                            .as_deref()
                            .map(|base| uniques_of_base(&catalog.item_types, base))
                            .unwrap_or_default()
                            .into_iter()
                            .map(str::to_owned)
                            .collect()
                    }
                    _ => Vec::new(),
                };
                let (unique, only_unique) = if uniques.len() > 1 {
                    let choice = UniqueChoice {
                        names: uniques,
                        picked: None,
                        recognition: Recognition::Looking,
                    };
                    (Some(choice), None)
                } else {
                    (None, uniques.into_iter().next())
                };
                state.filter_ui = filters
                    .iter()
                    .map(|filter| FilterRowUi::new(cx, filter))
                    .collect();
                state.filters = filters;
                state.priced_by_market = matches!(route, SearchRoute::Market { .. });
                // Only a filtered search goes by the rows a profile sets up, and a trial item's
                // one row, its area level, is searched alike in every profile but Crafting Base,
                // which drops it: no profile to pick for it.
                state.profile = (filtered && item.trials.is_none()).then_some(profile);
                let misc = match &route {
                    SearchRoute::Filtered { scope } => Some(scope.misc),
                    _ => None,
                };
                state.corruption = misc.and_then(|misc| misc.corrupted.map(StateFilter::matching));
                state.sanctification = misc
                    .and_then(|misc| misc.sanctified)
                    .filter(|&sanctified| sanctified)
                    .map(StateFilter::matching);
                state.fracture = misc
                    .and_then(|misc| misc.fractured)
                    .filter(|&fractured| fractured)
                    .map(StateFilter::matching);
                state.identification =
                    misc.and_then(|misc| misc.identified.map(StateChoice::matched));
                state.rarity = match &route {
                    SearchRoute::Filtered { scope } => scope.rarity.and_then(|default| {
                        trade_client::rarity_choices(default, &item).map(|choices| RarityChoice {
                            choices,
                            current: default,
                        })
                    }),
                    _ => None,
                };
                state.scope = scope;
                state.unique = unique;
                state.only_unique = only_unique;
                state.item = Some(item);
                state.problem = None;
                state.show_hidden = false;
                state.results_sort = ResultsSort::default();
                state.listings_wanted = false;
                state.one_fewer_next = false;
                state.roll_drag = None;
                state.listing_status = state.settings.listing_status.into();
                state.search = SearchState::NotSearched;
            }
            Err(err) => {
                log::warn!("not parsed: {err:?}");
                state.show_problem(Problem::Unparsed {
                    error: err,
                    saved: None,
                });
            }
        }
        cx.notify();
        (has_item, diagnosis)
    });
    check_clock::with(|check| check.parsed(parse_start, check_clock::now_thread()));
    // An unidentified unique of a base with several: its art, read off the screen now -- before
    // the panel this check shows is drawn -- tells which one it is, before anything is searched.
    let looking = view.read_with(cx, |state, _| {
        state
            .unique
            .as_ref()
            .is_some_and(|choice| choice.recognition == Recognition::Looking)
            .then_some(state.check_generation)
    });
    let look = if looking.is_some() {
        cursor.and_then(item_art::look_around)
    } else {
        None
    };

    // With `KEEP_ITEM_TEXTS_ENV` set every checked text is kept, not only the troubled ones.
    let diagnosis =
        diagnosis.or_else(|| std::env::var_os(KEEP_ITEM_TEXTS_ENV).map(|_| UnparsedReason::Sample));
    if let Some(reason) = diagnosis {
        match save_unparsed(&paths::unparsed_dir(), &text, reason) {
            // A rejected item says where its text went, so the player can send it in.
            Ok(path) if reason == UnparsedReason::Rejected => view.update(cx, |state, cx| {
                if let Some(Problem::Unparsed { saved, .. }) = &mut state.problem {
                    *saved = Some(path);
                    cx.notify();
                }
            }),
            Ok(_) => {}
            Err(err) => log::warn!("saving the item text failed: {err:#}"),
        }
    }

    // Detached: the next press -- another check, a quick action -- must not wait on the network
    // (a wait for the trade API's limits alone can take `trade_budget::MAX_HOLD_WAIT`). A newer
    // search supersedes this one through `search_generation`, and it sends no more searches then.
    if let Some(check) = looking {
        let view = view.clone();
        cx.spawn(async move |cx| recognize_unique(&view, cx, look, check).await)
            .detach();
    } else if has_item {
        let view = view.clone();
        cx.spawn(async move |cx| run_search(&view, cx).await)
            .detach();
    }
    // A unique shows poe2scout's price too: fresh prices for it, if the league's are stale.
    let scout_refresh = view.read_with(cx, |state, _| {
        let unique = state
            .item
            .as_ref()
            .is_some_and(|item| item.rarity == Some(ItemRarity::Unique));
        unique.then(|| (state.http_client.clone(), state.league.clone()))
    });
    if let Some((client, league)) = scout_refresh {
        let view = view.clone();
        cx.spawn(async move |cx| {
            if let Err(err) = current_scout(&view, cx, &client, &league).await {
                log::warn!("{err:#}");
            }
        })
        .detach();
    }
}

/// Set (to anything) to keep every checked item's text beside the troubled ones: real client
/// copies to build parser fixtures from, e.g. by sweeping an inventory.
const KEEP_ITEM_TEXTS_ENV: &str = "POE2_ORACLE_KEEP_ITEM_TEXTS";

/// Why an item text is kept for diagnosis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnparsedReason {
    /// The parser refused the text.
    Rejected,
    /// The item parsed, but some stat lines matched nothing in the site's stat catalog.
    UnreadLines,
    /// Kept because `KEEP_ITEM_TEXTS_ENV` asks for every text.
    Sample,
}

/// How many kept item texts stay on disk; the oldest go first.
const UNPARSED_KEEP: usize = 100;

/// Any stat line the parser couldn't resolve to a trade stat id -- inside a resolved modifier, or
/// a whole modifier none of whose lines resolved (`ParsedItem::unknown_mods`).
fn has_unread_lines(item: &ParsedItem) -> bool {
    !item.unknown_mods.is_empty()
        || item
            .mods
            .iter()
            .flat_map(|modifier| &modifier.stats)
            .any(|stat| stat.stat_id.is_none())
}

/// Writes `text` into `dir` as `<unix millis>-<reason>.txt`, then drops the oldest files beyond
/// `UNPARSED_KEEP` (the millisecond prefix sorts them oldest first).
fn save_unparsed(dir: &Path, text: &str, reason: UnparsedReason) -> Result<PathBuf> {
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let suffix = match reason {
        UnparsedReason::Rejected => "rejected",
        UnparsedReason::UnreadLines => "unread-lines",
        UnparsedReason::Sample => "sample",
    };
    let path = dir.join(format!("{millis}-{suffix}.txt"));
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;

    let mut kept: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
        .collect();
    if kept.len() > UNPARSED_KEEP {
        kept.sort();
        for old in &kept[..kept.len() - UNPARSED_KEEP] {
            let _ = fs::remove_file(old);
        }
    }
    Ok(path)
}

/// Which parser language and trade site `text` belongs to. The copied item's first line names its
/// language unambiguously (`item_parser::detect_item_language`), so it decides: a `client_language`
/// the player set that disagrees with the item in hand (report #21 -- a Russian client left on
/// English) must not make the app reject an item it can plainly read. `forced`
/// (`Settings::client_language`) is only a fallback for text with no language marker at all. `None`
/// for a client language this app can't parse (the poll accepts every language, so this is a real,
/// reportable case).
fn item_site(text: &str, forced: Option<ItemLanguage>) -> Option<(ItemLanguage, TradeSite)> {
    match item_parser::detect_item_language(text).or(forced)? {
        ItemLanguage::English => Some((ItemLanguage::English, TradeSite::International)),
        ItemLanguage::Russian => Some((ItemLanguage::Russian, TradeSite::Russian)),
    }
}

/// Re-runs search for whatever item/filters are currently in `state` -- the same entry point the
/// initial post-parse auto-search uses, and what the UI calls again when the user presses Enter
/// in a filter input or clicks the Search affordance (neither editing a filter's checkbox/min/max
/// nor building the filter list itself triggers this on its own -- matches the reference's own
/// lack of any debounce anywhere in its codebase).
pub async fn run_search(view: &Entity<PriceCheckApp>, cx: &mut AsyncApp) {
    let prepared = view.update(cx, |state, cx| {
        // A weighted sum goes out only while the site takes one from the session
        // (`search_session`): rows built with sums before it stopped -- the site refused one, the
        // player signed out -- are built again without them first, as «Искать без сумм» does,
        // whatever asked for the search.
        if search_session(cx) == stat_filters::Session::Anonymous
            && state
                .filters
                .iter()
                .any(|filter| filter.enabled && filter.weighted_sum)
            && state.build_without_sums(cx)
        {
            log::info!("no weighted sums without an accepted sign-in: the rows are built again");
        }
        // An unidentified unique of a base with several is searched only once its art told which
        // one it is, or the player did: the base's uniques together say nothing of this one.
        if state
            .unique
            .as_ref()
            .is_some_and(|choice| choice.picked.is_none())
        {
            return None;
        }
        let item = state.item.as_ref()?;
        let catalog = state.catalog(state.site);
        let mut route = trade_client::route_search(item, &catalog.currencies, &catalog.item_types);
        if state.listings_wanted && matches!(route, SearchRoute::Market { .. }) {
            route = SearchRoute::Exact {
                exact_type: item.name.clone(),
            };
        }
        if let (SearchRoute::Filtered { scope }, Some(choice)) = (&mut route, &state.scope) {
            *scope = choice.current().clone();
        }
        if let (SearchRoute::Filtered { scope }, Some(name)) = (
            &mut route,
            state.unique.as_ref().and_then(UniqueChoice::picked_name),
        ) {
            scope.name = Some(name.to_owned());
        }
        if let SearchRoute::Filtered { scope } = &mut route {
            if let Some(choice) = state.corruption {
                scope.misc.corrupted = choice.filter();
            }
            if let Some(choice) = state.sanctification {
                scope.misc.sanctified = choice.filter();
            }
            if let Some(choice) = state.fracture {
                scope.misc.fractured = choice.filter();
            }
            if state.identification.is_some_and(|choice| !choice.on) {
                scope.misc.identified = None;
            }
        }
        if let (SearchRoute::Filtered { scope }, Some(choice)) = (&mut route, state.rarity) {
            scope.rarity = Some(choice.current);
        }
        if let SearchRoute::Filtered { scope } = &mut route {
            scope.price = state.price_currency;
        }
        // The relaxed search the player asked for, this once (`search_one_fewer`).
        let one_fewer = std::mem::take(&mut state.one_fewer_next)
            .then(|| trade_client::one_fewer_match(&state.filters))
            .flatten();
        if let (SearchRoute::Filtered { scope }, Some((least, _))) = (&mut route, one_fewer) {
            scope.stat_match = StatMatch::AtLeast(least);
        }
        let item_types = &state.catalog(state.site).item_types;
        item_refs::word_for_site(&mut route, item_types);
        let item_name =
            item_refs::site_name(&[RefKind::Item, RefKind::Gem], &item.name, item_types).to_owned();
        let session = search_session(cx);
        state.searched_as = session;
        state.searched_one_fewer = one_fewer.is_some();
        let key = search_key(
            state.site,
            &state.league,
            state.listing_status,
            session,
            &route,
            &state.filters,
        );
        let cached = state.cached_results(&key);
        // One line per check: what was checked and how it's priced -- with the outcome line
        // below, the audit trail of a session's checks.
        log::info!(
            "{} / {} [{}] -> {} in {}",
            item.name,
            item.base_type.as_deref().unwrap_or("-"),
            item.category
                .as_ref()
                .map_or("-", |category| category.id.as_str()),
            match &route {
                SearchRoute::Market { .. } => "market".to_owned(),
                SearchRoute::Exact { .. } => "exact".to_owned(),
                SearchRoute::Filtered { .. } => format!(
                    "filtered{}{}",
                    state
                        .profile
                        .map(|profile| format!(", {profile:?}"))
                        .unwrap_or_default(),
                    one_fewer
                        .map(|(least, of)| format!(", at least {least} of {of} stats"))
                        .unwrap_or_default()
                ),
            },
            state.league
        );
        state.search = SearchState::Searching;
        state.search_generation += 1;
        state.listing_actions.clear();
        cx.notify();
        Some((
            state.http_client.clone(),
            state.site,
            state.league.clone(),
            route,
            state.filters.clone(),
            state.listing_status,
            state.search_generation,
            (key, cached, item_name),
        ))
    });
    let Some((client, site, league, route, filters, status, generation, (key, cached, item_name))) =
        prepared
    else {
        return;
    };
    // The check isn't over till the outcome is in (`check_clock`).
    check_clock::with(|check| check.searching());
    let target = SearchTarget {
        client: &client,
        site,
        league: &league,
        status,
        generation,
        item_name: &item_name,
    };

    let from_cache = cached.is_some();
    let summed = filters
        .iter()
        .any(|filter| filter.enabled && filter.weighted_sum);
    let outcome = match cached {
        Some(results) => Ok(RouteOutcome::Listings(results)),
        None => execute_route(view, cx, &target, route, &filters).await,
    };
    if !from_cache && let Ok(RouteOutcome::Listings(results)) = &outcome {
        let results = results.clone();
        view.update(cx, |state, _| state.remember_results(key, results));
    }
    let listed =
        matches!(&outcome, Ok(RouteOutcome::Listings(results)) if !results.rows.is_empty());
    let on_exchange = matches!(&outcome, Ok(RouteOutcome::Market(_)));

    match &outcome {
        Ok(RouteOutcome::Market(price)) => {
            log::info!("  market {:.4} div", price.divine_value);
        }
        Ok(RouteOutcome::Scouted { value, unit }) => {
            log::info!(
                "  no exchange trades lately; poe2scout {value:.4} {}",
                unit.trade_id()
            );
        }
        Ok(RouteOutcome::Listings(results)) => log::info!(
            "  {} found, {} listed{}{}{}",
            results.total,
            results.rows.len(),
            results
                .relaxed
                .map(|(least, of)| format!(" matching {least} of {of} stats"))
                .unwrap_or_default(),
            if results.cheaper_further_down {
                ", cheaper ones may be further down"
            } else {
                ""
            },
            if from_cache { " (cached)" } else { "" }
        ),
        Err(err) if err.downcast_ref::<Abandoned>().is_some() => log::info!("  {err}"),
        Err(err) => log::warn!("search failed: {err:#}"),
    }
    view.update(cx, |state, cx| {
        if state.search_generation != generation {
            return;
        }
        // The listings are kept in the order the site gave them; the table shows them in the
        // order of the sort chosen, by the market's values where it is loaded (`display_order`):
        // the site compares currencies at rates of its own.
        state.search = match outcome {
            Ok(RouteOutcome::Market(price)) => SearchState::Market(price),
            Ok(RouteOutcome::Scouted { value, unit }) => SearchState::Scouted { value, unit },
            Ok(RouteOutcome::Listings(results)) if results.rows.is_empty() => SearchState::Empty {
                relaxed: results.relaxed,
            },
            Ok(RouteOutcome::Listings(results)) => SearchState::Matched {
                total: results.total,
                order: state.display_order(&results.rows),
                by_market: state.market.is_some(),
                rows: results.rows,
                trade_url: results.trade_url,
                relaxed: results.relaxed,
                cheaper_further_down: results.cheaper_further_down,
                left_out: results.left_out,
            },
            Err(err) if err.downcast_ref::<Abandoned>().is_some() => SearchState::NotSearched,
            Err(err) => {
                SearchState::Failed(SearchFailure::of(&err, summed, crate::session::held(cx)))
            }
        };
        cx.notify();
    });
    check_clock::with(|check| check.results(check_clock::now_thread()));
    // The rows' exchange-rate equivalents and the title bar's rate: a market that has aged is
    // asked for again once the listings show, which don't wait on it -- they fill in when it
    // arrives, and go without it when it doesn't.
    if listed {
        let _ = current_market(view, cx, &client, &league).await;
    }
    if on_exchange {
        load_week(view, cx, &client, &league).await;
    }
}

/// How a search's rows are built: with weighted sums only while the trade site takes one from the
/// session (`session::sums_allowed`).
fn search_session(cx: &App) -> stat_filters::Session {
    if crate::session::sums_allowed(cx) {
        stat_filters::Session::SignedIn
    } else {
        stat_filters::Session::Anonymous
    }
}

/// The trade site's own results page for `query_id` -- on the item's site, so a Russian item's
/// link opens the Russian trade site like EE2's does.
fn trade_site_url(site: TradeSite, league: &str, query_id: &str) -> String {
    format!(
        "{}/trade2/search/poe2/{}/{query_id}",
        site.origin(),
        trade_client::encode_league(league)
    )
}

/// A trade search's listing rows, plus the search's own total and trade-site link.
#[derive(Clone)]
struct SearchResults {
    /// In the order the site gave them, as `SearchState::Matched::rows`.
    rows: Vec<ListingRow>,
    total: u64,
    trade_url: String,
    /// See `SearchState::Matched::relaxed`.
    relaxed: Option<(u32, u32)>,
    /// Whether the note under "Found:" says cheaper listings in exalted or divine may be further
    /// down: kept with the rows, so a repeated search answered from the cache says it too.
    cheaper_further_down: bool,
    /// See `SearchState::Matched::left_out`.
    left_out: Vec<LeftOut>,
}

/// What pricing an item produced: trade listings, an exchange item's market price, or -- for one
/// GGG's record of the exchange doesn't price -- poe2scout's.
enum RouteOutcome {
    Listings(SearchResults),
    Market(MarketPrice),
    Scouted { value: f64, unit: PriceUnit },
}

/// What every request of one search shares.
struct SearchTarget<'a> {
    client: &'a Arc<dyn HttpClient>,
    site: TradeSite,
    league: &'a str,
    status: ListingStatus,
    /// `PriceCheckApp::search_generation` when this search started.
    generation: u64,
    /// The item's own name, as the site has it: what an exchange item neither market source prices
    /// is searched by.
    item_name: &'a str,
}

async fn execute_route(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    target: &SearchTarget<'_>,
    route: SearchRoute,
    filters: &[stat_filters::SearchFilter],
) -> Result<RouteOutcome> {
    let SearchTarget {
        client,
        league,
        item_name,
        ..
    } = *target;
    match route {
        SearchRoute::Market { trade_id } => {
            let market = match current_market(view, cx, client, league).await {
                Ok(market) => market,
                // Neither GGG's record nor poe2scout within reach, nor kept: the trade site's own
                // listings still price the item, if more roughly -- better than no price at all.
                Err(err) => {
                    log::warn!("{err:#}; pricing {trade_id} from trade listings instead");
                    return exact_listings(view, cx, target, item_name).await;
                }
            };
            if let Some(price) = market.price(&trade_id) {
                return Ok(RouteOutcome::Market(price.clone()));
            }
            // Not every exchange item changes hands every few hours -- a Regal Shard, most of a
            // thin league's runes -- and without GGG's record nothing has a GGG price. poe2scout's
            // price stands in without spending the trade API's IP budget -- the player can still
            // ask for the listings -- and without one, the trade listings by name.
            match market.scout_price(&trade_id) {
                Some((value, unit)) => Ok(RouteOutcome::Scouted { value, unit }),
                None => exact_listings(view, cx, target, item_name).await,
            }
        }
        SearchRoute::Filtered { scope } => {
            // One search, as the player asked for it or as near to it as the site takes: when it
            // finds nothing the panel offers the broader ones (`choose_profile`,
            // `search_one_fewer`) rather than spending the trade site's limit on them unasked.
            let (found, light) = search_within_limit(view, cx, target, &scope, filters).await?;
            let (scope, filters, left_out) = match light {
                Some(light) => (light.scope, light.filters, light.left_out),
                None => (scope, filters.to_vec(), Vec::new()),
            };
            let mut results = fetch_listings(view, cx, target, found, scope.price).await?;
            if let StatMatch::AtLeast(least) = scope.stat_match {
                results.relaxed = Some((least, trade_client::enabled_stat_rows(&filters)));
            }
            results.left_out = left_out;
            Ok(RouteOutcome::Listings(results))
        }
        SearchRoute::Exact { exact_type } => exact_listings(view, cx, target, &exact_type).await,
    }
}

/// How many times one check's search may be refused as too complex: whole, at the most the site
/// was known to take, and at its strictest.
const MAX_TOO_COMPLEX: usize = 3;

/// Sends the search of `filters` in `scope`: whole, or -- where the trade site takes nothing this
/// complex now (`complexity::Gauge`) -- as much of it as it takes (`complexity::lighten`), which
/// comes with the answer. A search refused as too complex goes out again simpler: the site tells
/// its limit in no other way, and moves it without a word.
async fn search_within_limit(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    target: &SearchTarget<'_>,
    scope: &SearchScope,
    filters: &[stat_filters::SearchFilter],
) -> Result<(SearchOutcome, Option<Light>)> {
    let SearchTarget {
        client,
        site,
        league,
        status,
        generation,
        ..
    } = *target;
    let session = cx.update(|cx| search_session(cx));
    let whole = complexity::of_search(scope, filters, status);
    // The refusals so far: how complex the last search refused was, and what the site said.
    let mut refusals = 0;
    let mut refused: Option<(u32, anyhow::Error)> = None;
    loop {
        let limit = view.update(cx, |state, _| {
            state.gauge(session).limit(whole, Instant::now())
        });
        let light = limit.and_then(|limit| complexity::lighten(scope, filters, status, limit));
        let (scope, filters) = match &light {
            Some(light) => (&light.scope, light.filters.as_slice()),
            None => (scope, filters),
        };
        let complexity = complexity::of_search(scope, filters, status);
        // No simpler than what was refused: this is as simple as it gets.
        if let Some((_, err)) = refused.take_if(|(refused, _)| complexity >= *refused) {
            return Err(err);
        }
        let result = send_when_allowed(
            view,
            cx,
            generation,
            Endpoint::Search,
            |mut limiter| async move {
                let asked = Instant::now();
                let result = trade_client::search_with_filters(
                    client,
                    site,
                    league,
                    scope,
                    filters,
                    status,
                    &mut limiter,
                )
                .await;
                check_clock::with(|check| check.searched(asked.elapsed()));
                (result, limiter)
            },
        )
        .await;
        let err = match result {
            Ok(found) => {
                view.update(cx, |state, _| state.gauge(session).took(complexity));
                if let Some(light) = &light {
                    log::info!(
                        "  searched simpler, {complexity} of {whole}, without {:?}",
                        light.left_out
                    );
                }
                return Ok((found, light));
            }
            Err(err) => err,
        };
        let too_complex = err
            .downcast_ref::<TradeApiError>()
            .is_some_and(TradeApiError::is_too_complex);
        if !too_complex {
            return Err(err);
        }
        log::info!("  too complex for the trade site now: {complexity}");
        view.update(cx, |state, _| {
            state.gauge(session).refused(complexity, Instant::now());
        });
        // A weighted sum refused may be the session's doing: the site takes none from a session
        // that isn't signed in any more. No search is built with a sum until the account page
        // accepts the session again (`session::sum_refused`).
        if filters
            .iter()
            .any(|filter| filter.enabled && filter.weighted_sum)
        {
            log::warn!("the trade site refused a weighted sum; checking the session again");
            cx.update(crate::session::sum_refused);
        }
        refusals += 1;
        if refusals == MAX_TOO_COMPLEX {
            return Err(err);
        }
        refused = Some((complexity, err));
    }
}

/// The listings of an exact search by type (EE2's exact search): the `Exact` route, and the
/// fallback for an exchange item the market has no price for, or no market at all.
async fn exact_listings(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    target: &SearchTarget<'_>,
    exact_type: &str,
) -> Result<RouteOutcome> {
    let result = send_when_allowed(
        view,
        cx,
        target.generation,
        Endpoint::Search,
        |mut limiter| async move {
            let asked = Instant::now();
            let result = trade_client::search_exact(
                target.client,
                target.site,
                target.league,
                exact_type,
                target.status,
                &mut limiter,
            )
            .await;
            check_clock::with(|check| check.searched(asked.elapsed()));
            (result, limiter)
        },
    )
    .await?;
    Ok(RouteOutcome::Listings(
        fetch_listings(view, cx, target, result, PriceCurrency::Any).await?,
    ))
}

/// How long a search's listings are reused for the same search -- the same item checked again,
/// or filters edited back: listings change over minutes, and the trade API's windows are tight.
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(120);
/// How many recent searches are kept.
const SEARCH_CACHE_ENTRIES: usize = 8;

/// Everything that decides a search's listings: site, league, sellers, whether the player is
/// signed in -- the site then takes more complex searches (`search_within_limit`) -- how the item
/// is routed, and every filter row as it stands.
fn search_key(
    site: TradeSite,
    league: &str,
    status: ListingStatus,
    session: stat_filters::Session,
    route: &SearchRoute,
    filters: &[stat_filters::SearchFilter],
) -> String {
    let route = match route {
        SearchRoute::Market { trade_id } => format!("market {trade_id}"),
        SearchRoute::Exact { exact_type } => format!("exact {exact_type}"),
        SearchRoute::Filtered { scope } => format!("filtered {scope:?}"),
    };
    format!("{site:?} {league} {status:?} {session:?} {route} {filters:?}")
}

/// The first listings of a search -- the `Filtered` and `Exact` routes' shared second step --
/// with a seller's repeated listings folded into one row, as EE2 shows them. `price` is the
/// currency the player limited the prices to (none for an exact search, which has no price
/// filter): the note under "Found:" warns that cheaper listings in exalted or divine may be
/// further down the trade site's order when the page gives reason to think so
/// (`results_sort::cheaper_may_be_further_down`).
async fn fetch_listings(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    target: &SearchTarget<'_>,
    outcome: SearchOutcome,
    price: PriceCurrency,
) -> Result<SearchResults> {
    let trade_url = trade_site_url(target.site, target.league, &outcome.query_id);
    let (listings, fetched) = fetch_page(view, cx, target, &outcome).await?;
    // Asked of the listings as the site gave them, not of the rows they fold into: a listing that
    // joined a seller's other row still shows how far the page reaches.
    let cheaper_further_down = cheaper_further_down_wanted(view, cx, price, &listings);
    let mut groups = Vec::new();
    trade_client::group_listings(&mut groups, listings);
    Ok(SearchResults {
        rows: groups
            .into_iter()
            .map(|group| ListingRow::new(group, fetched))
            .collect(),
        total: outcome.total,
        trade_url,
        relaxed: None,
        cheaper_further_down,
        left_out: Vec::new(),
    })
}

/// Whether the first page's `listings` of a search say that cheaper listings in exalted or divine
/// may be further down (`results_sort::cheaper_may_be_further_down`), by the market as loaded now.
fn cheaper_further_down_wanted(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    price: PriceCurrency,
    listings: &[FetchedItem],
) -> bool {
    if price != PriceCurrency::Any {
        return false;
    }
    let market = view.read_with(cx, |state, _| {
        state.market.as_ref().map(|(market, _)| Arc::clone(market))
    });
    let page: Vec<RowKeys<'_>> = listings.iter().map(RowKeys::of).collect();
    results_sort::cheaper_may_be_further_down(price, &page, |currency| {
        market.as_deref()?.value_in_divines(currency)
    })
}

/// The listings of a search's first page -- `FETCH_PAGES` fetches of up to `FETCH_PAGE_SIZE` -- and
/// when the first fetch went out: the listings' tokens are timed from it (`ListingRow::new`).
/// Unpriced listings are left out: they are dropped before grouping, so they can't decide which
/// rows count as a seller's "last two".
async fn fetch_page(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    target: &SearchTarget<'_>,
    outcome: &SearchOutcome,
) -> Result<(Vec<FetchedItem>, Instant)> {
    let mut listings = Vec::new();
    let mut fetched = None;
    for ids in outcome
        .listing_ids
        .chunks(FETCH_PAGE_SIZE)
        .take(FETCH_PAGES)
    {
        let result = send_when_allowed(
            view,
            cx,
            target.generation,
            Endpoint::Fetch,
            |mut limiter| {
                fetched.get_or_insert_with(Instant::now);
                async move {
                    let asked = Instant::now();
                    let result = trade_client::fetch(
                        target.client,
                        target.site,
                        ids,
                        &outcome.query_id,
                        &mut limiter,
                    )
                    .await;
                    check_clock::with(|check| check.fetched(asked.elapsed()));
                    (result, limiter)
                }
            },
        )
        .await?;
        listings.extend(result.into_iter().filter(|item| item.price.is_some()));
    }
    Ok((listings, fetched.unwrap_or_else(Instant::now)))
}

/// A search the player left before it went out -- they checked another item, or closed the panel
/// -- which sends nothing: its room in the trade site's limits is the next check's.
#[derive(Debug)]
struct Abandoned;

impl std::fmt::Display for Abandoned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("search not sent: the player left the check")
    }
}

impl std::error::Error for Abandoned {}

/// How often a wait for the trade API's limits counts down in the panel and asks the limits
/// again (`limiter_for_request`).
const LIMIT_COUNTDOWN_STEP: Duration = Duration::from_secs(1);

/// Sends one request to `endpoint` -- a search or a fetch -- waiting out what the trade site's
/// answers ask for (`limiter_for_request`) and sending it again when the site refuses it: a
/// refusal (`429`) teaches the limiter its `Retry-After`, so the next go round the loop waits
/// that wait out, counting down in the panel, and then resends. The app itself never spaces
/// requests out: only the site's own word holds one. After `MAX_REFUSALS` resends the refusal is
/// returned, for the panel to say when to try again.
async fn send_when_allowed<T, F, Fut>(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    generation: u64,
    endpoint: Endpoint,
    mut send: F,
) -> Result<T>
where
    F: FnMut(RateLimiter) -> Fut,
    Fut: Future<Output = (Result<T>, RateLimiter)>,
{
    let mut refusals = 0;
    loop {
        let limiter = limiter_for_request(view, cx, generation, endpoint).await?;
        let (result, limiter) = send(limiter).await;
        store_limiter(view, cx, endpoint, limiter);
        match result {
            Err(err) if is_refusal(&err) && refusals < MAX_REFUSALS => {
                refusals += 1;
                log::info!(
                    "trade API refused a {endpoint:?} request; waiting its wait out and sending \
                     it again ({refusals}/{MAX_REFUSALS})"
                );
            }
            other => return other,
        }
    }
}

/// Whether the request's error is the trade API refusing it for its rate limit (HTTP `429`, or
/// the `Rate limit exceeded` envelope), rather than a network problem or a bad query.
fn is_refusal(err: &anyhow::Error) -> bool {
    err.downcast_ref::<TradeApiError>()
        .is_some_and(|api| api.is_rate_limited())
}

/// A copy of `endpoint`'s limiter for the next request, once the trade API's limits let it go
/// (`Budget::hold`): a wait they ask for is sat out counting down in the panel, if this is still
/// the current search, and a wait longer than a request sits out refuses it at once. A check the
/// player has left -- they checked another item, or closed the panel -- sends no search, and
/// nothing it would have had to wait for (`Abandoned`); the fetch of a search already sent still
/// goes. The network calls need
/// `&mut RateLimiter` outside any `state.update` borrow, so each request works on this copy and
/// `store_limiter` merges it back -- on failure too: a 429 teaches the limiter the restriction.
async fn limiter_for_request(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    generation: u64,
    endpoint: Endpoint,
) -> Result<RateLimiter> {
    // Whether the panel offers to sign in, settled as the wait starts: an offer that came or went
    // with the last seconds would move what the player is about to click.
    let mut offer = None;
    loop {
        let (hold, left) = view.read_with(cx, |state, _| {
            (
                state.budget.hold(endpoint),
                state.search_generation != generation || !state.visible,
            )
        });
        match hold {
            Hold::Go if !left || endpoint != Endpoint::Search => break,
            Hold::Stop(limited) if !left => return Err(limited.into()),
            Hold::Wait(Held { wait, sign_in }) if !left => {
                if offer.is_some() || wait > WORTH_SAYING {
                    show_search_state(
                        view,
                        cx,
                        generation,
                        SearchState::RateLimiting {
                            wait_secs: wait.as_secs_f64().ceil() as u64,
                            sign_in: *offer.get_or_insert(sign_in),
                        },
                    );
                }
                cx.background_executor()
                    .timer(wait.min(LIMIT_COUNTDOWN_STEP))
                    .await;
            }
            _ => return Err(Abandoned.into()),
        }
    }
    if offer.is_some() {
        show_search_state(view, cx, generation, SearchState::Searching);
    }
    Ok(view.update(cx, |state, _| state.budget.spend(endpoint)))
}

fn show_search_state(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    generation: u64,
    search: SearchState,
) {
    view.update(cx, |state, cx| {
        if state.search_generation == generation {
            state.search = search;
            cx.notify();
        }
    });
}

/// Merges a request's limiter copy back (`Budget::learn`).
fn store_limiter(
    view: &Entity<PriceCheckApp>,
    cx: &mut AsyncApp,
    endpoint: Endpoint,
    limiter: RateLimiter,
) {
    view.update(cx, |state, _cx| state.budget.learn(endpoint, &limiter));
}

/// A rejected item text's problem in the interface language.
fn describe_parse_error(err: &ParseError) -> String {
    match err {
        ParseError::Empty => tr!("Couldn't read the item").to_owned(),
        // The clipboard poll only returns text that looks like an item in *some* client
        // language, so reaching this means a client language the parser doesn't cover.
        ParseError::UnknownLanguage | ParseError::WrongLanguage { .. } => {
            tr!("Couldn't read the item: only the English and Russian game clients are supported")
                .to_owned()
        }
        ParseError::MissingNameplate => {
            tr!("Couldn't read the item: its name wasn't found").to_owned()
        }
        ParseError::UnrecognizedItemClass(class) => tr!(
            "Couldn't read the item: unknown item class “{class}”",
            class = class
        ),
        ParseError::Unrevealed => tr!(
            "This is a vendor's gamble: which item it is shows only once you buy it. Items like \
             this aren't sold on the trade site."
        )
        .to_owned(),
    }
}

/// The trade site's refusal, said the way the player can act on it: when to try again. Only the
/// facts the log shows -- the site asked for a wait -- and that the market prices, which don't go
/// through the trade API, still work. Player report #18 (2026-10-20): the player disputed what
/// the site does with searches and whose requests it counts, so the message claims neither.
fn rate_limit_message(retry_after_secs: Option<u64>) -> String {
    let when = match retry_after_secs {
        Some(secs) => tr!("in {wait}", wait = i18n::duration_secs(secs)),
        None => tr!("a little later").to_owned(),
    };
    tr!(
        "The trade site has limited searches for a while — try again {when}. Currency Exchange \
         prices still work.",
        when = when
    )
}

fn ctrl_is_down() -> bool {
    // High bit of the return value indicates the key is currently down; `GetAsyncKeyState`
    // returns a `u16`-repr `SHORT` in the `windows` crate, so a "negative" (high-bit-set) value
    // is the down state.
    (unsafe { GetAsyncKeyState(VK_CONTROL.0.into()) } as i16) < 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const RU_ITEM: &str = "Класс предмета: Сапоги\r\nРедкость: Уникальный\r\nБастион Оберна\r\n";
    const EN_ITEM: &str = "Item Class: Gloves\r\nRarity: Rare\r\nName\r\n";

    #[test]
    fn item_site_follows_the_copied_items_language_over_a_mismatched_setting() {
        // Report #21: a Russian item while the client-language setting is English. The text's own
        // language wins, so the item is parsed in Russian (Russian trade site), not rejected.
        assert_eq!(
            item_site(RU_ITEM, Some(ItemLanguage::English)),
            Some((ItemLanguage::Russian, TradeSite::Russian))
        );
        // The symmetric mismatch is handled too.
        assert_eq!(
            item_site(EN_ITEM, Some(ItemLanguage::Russian)),
            Some((ItemLanguage::English, TradeSite::International))
        );
        // Auto (no forced language) and the matching settings resolve the same way.
        assert_eq!(
            item_site(RU_ITEM, None),
            Some((ItemLanguage::Russian, TradeSite::Russian))
        );
        assert_eq!(
            item_site(EN_ITEM, None),
            Some((ItemLanguage::English, TradeSite::International))
        );
        // Text with no language marker at all falls back to the forced setting, else None.
        assert_eq!(
            item_site("not an item", Some(ItemLanguage::Russian)),
            Some((ItemLanguage::Russian, TradeSite::Russian))
        );
        assert_eq!(item_site("not an item", None), None);
    }
}
