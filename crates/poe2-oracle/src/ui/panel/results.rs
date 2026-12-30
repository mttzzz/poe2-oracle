//! Searching and what it finds: the profile select and «Минимум тира» above the stats, the
//! «Поиск» plate with the sellers and price selects beside it, the search status -- with the
//! broader searches offered when nothing matched -- and the listings table, each of its rows a
//! part of the panel of its own (`part`).

use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, FontWeight, IntoElement, MouseButton,
    MouseDownEvent, Render, SharedString, Window, div, img, prelude::*, rgb,
};

use oracle_protocol::UsageCount;
use poe2_domain::ParsedItem;
use stat_filters::SearchProfile;
use trade_client::complexity::LeftOut;
use trade_client::rates::PriceUnit;
use trade_client::whisper::{Action, Outcome};
use trade_client::{AccountStatus, ListedItem, ListedMod, ListingStatus, PriceCurrency};

use crate::i18n;
use crate::item_refs::{self, RefKind};
use crate::league_chip;
use crate::lighter_note;
use crate::listing_match::{self, Asked, WantedStat};
use crate::price_check::{
    ActionState, ListingRow, PriceCheckApp, Recognition, SearchFailure, SearchState, UniqueChoice,
};
use crate::relative_time;
use crate::results_sort::{ResultsSort, SortColumn};
use crate::tour::Stop;
use crate::tr;
use crate::ui::fonts;
use crate::ui::hint as hints;
use crate::ui::item_card::{CardPrice, ItemCard, ModMark, render_item_card};
use crate::ui::settings_view::login_problem;
use crate::ui::style::{
    ButtonKind, CONTROL_RADIUS, alpha, button, ease_hover, glow, inner_glow, link, menu_row, plate,
    select, small_button,
};
use crate::ui::theme::{
    BORDER_GOLD, BORDER_ROW, GOLD, GOLD_LIGHT, MARK_WARNING, PRICE_RISE, STATUS_AFK,
    STATUS_OFFLINE, STATUS_ONLINE, TEXT, TEXT_DIM, TEXT_MUTED, TEXT_NOTE, TEXT_WARNING, TIER_TOP,
    blend, rems_from_px,
};
use crate::ui::tour;
use crate::usage;

use super::filters::stat_text;
use super::format::{amount_in, currency_img, format_value};
use super::market::render_market_card;
use super::menu::render_menu;
use super::part::{Piece, Placer};

/// A listing row's height.
pub(super) const LISTING_ROW_HEIGHT: f32 = 30.;
const PRICE_COLUMN: f32 = 150.;
const LEVEL_COLUMN: f32 = 30.;
const LISTED_COLUMN: f32 = 100.;
/// The profile menu is at least this wide, so each profile's note fits on one line.
const PROFILE_MENU_WIDTH: f32 = 200.;
/// The «Поиск» plate is at least this wide beside the selects; a narrower row puts the selects
/// under it.
const SEARCH_MIN_WIDTH: f32 = 140.;

/// The profiles the select offers, in PoE Overlay II's order.
const PROFILES: [SearchProfile; 4] = [
    SearchProfile::QuickPrice,
    SearchProfile::ExactMatch,
    SearchProfile::Broad,
    SearchProfile::CraftingBase,
];

/// The row above the stats: how the search reads the item -- its profile, PoE Overlay II's
/// evaluate profiles, for an item searched by its rows -- and on the right «Минимум тира», while a
/// checked row has a tier to take its minimum from. `None` when there is neither.
pub(super) fn render_toolbar(
    state: &PriceCheckApp,
    window: &Window,
    cx: &Context<PriceCheckApp>,
) -> Option<impl IntoElement> {
    let tier_minimums = state.has_tier_minimums();
    if state.profile.is_none() && !tier_minimums {
        return None;
    }
    let profile = state.profile.map(|profile| {
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .text_size(rems_from_px(12.))
                    .text_color(rgb(TEXT_DIM))
                    .child(tr!("Profile:")),
            )
            .child(
                div()
                    .id("profile")
                    .flex()
                    .flex_col()
                    .min_w_0()
                    // The hint would cover the menu hanging below: none while it's open.
                    .when(!state.profile_menu, |this| {
                        this.tooltip(hints::hint(tr!(
                            "How to search for this item: which stats are checked and their \
                             minimums. Picking a profile searches again at once."
                        )))
                    })
                    .child(select(
                        "select",
                        profile_label(profile),
                        true,
                        cx.listener(|view, _event: &MouseDownEvent, _window, cx| {
                            view.set_profile_menu(true, cx);
                        }),
                    ))
                    .when(state.profile_menu, |this| {
                        this.child(render_profile_menu(state, window, cx))
                    }),
            )
    });
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems_from_px(8.))
            .pt(rems_from_px(6.))
            .children(profile)
            .when(tier_minimums, |this| {
                this.child(
                    action_button(
                        "tier-minimums",
                        tr!("Tier minimum"),
                        tr!(
                            "Sets the minimum of every checked stat with a known tier to the \
                             bottom of that tier: the search finds items with the same tier or \
                             better. Search with the “Search” button."
                        ),
                        PriceCheckApp::set_tier_minimums,
                        cx,
                    )
                    .ml_auto(),
                )
            }),
    )
}

/// A profile's name, as the select and its menu say it.
fn profile_label(profile: SearchProfile) -> &'static str {
    match profile {
        SearchProfile::QuickPrice => tr!("Quick price"),
        SearchProfile::ExactMatch => tr!("Exact match"),
        SearchProfile::Broad => tr!("Broad −10%"),
        SearchProfile::CraftingBase => tr!("Crafting base"),
    }
}

/// What a profile searches, under its name in the menu.
fn profile_note(profile: SearchProfile) -> &'static str {
    match profile {
        SearchProfile::QuickPrice => tr!("up to 4 most valuable stats, your rolls as minimums"),
        SearchProfile::ExactMatch => tr!("all stats, your rolls as minimums"),
        SearchProfile::Broad => tr!("checked stats, minimums 10% lower"),
        SearchProfile::CraftingBase => tr!("implicit and fractured stats on the same base"),
    }
}

/// The profile select's menu: every profile with what it searches under its name, the current
/// one marked; a pick sets the rows up and searches (`PriceCheckApp::choose_profile`).
fn render_profile_menu(
    state: &PriceCheckApp,
    window: &Window,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let rows = PROFILES.into_iter().enumerate().map(|(index, profile)| {
        menu_row(
            index,
            state.profile == Some(profile),
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(profile_label(profile))
                .child(
                    div()
                        .text_size(rems_from_px(12.))
                        .text_color(rgb(TEXT_DIM))
                        .child(profile_note(profile)),
                ),
            cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                view.choose_profile(profile, cx);
            }),
        )
    });
    render_menu(
        "profile-menu",
        rows,
        PROFILE_MENU_WIDTH,
        |view, cx| view.set_profile_menu(false, cx),
        window,
        cx,
    )
}

/// The bronze «Поиск» plate: re-runs the search with the current checkboxes and bounds (Enter in
/// a bound input does too). Dimmed and deaf while a search runs.
fn render_search_button(state: &PriceCheckApp, cx: &Context<PriceCheckApp>) -> impl IntoElement {
    let busy = matches!(
        state.search,
        SearchState::Searching | SearchState::RateLimiting { .. }
    );
    let face = fonts::interface_font();
    let search = div()
        .id("search")
        .flex()
        .items_center()
        .justify_center()
        .h(rems_from_px(36.))
        .rounded(rems_from_px(CONTROL_RADIUS))
        .border_1()
        .font_family(face.family)
        .font_weight(face.weight)
        .text_size(rems_from_px(16.))
        .map(|this| {
            if busy {
                this.child(tr!("Searching…"))
            } else {
                this.cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|view, _event: &MouseDownEvent, _window, cx| {
                            view.trigger_search(cx);
                        }),
                    )
                    .child(tr!("Search"))
            }
        });
    ease_hover("search", search, move |search, hover| {
        if busy {
            search
                .bg(plate(0.))
                .border_color(rgb(BORDER_GOLD))
                .text_color(rgb(TEXT_DIM))
        } else {
            search
                .bg(plate(hover))
                .border_color(rgb(blend(GOLD, GOLD_LIGHT, hover)))
                .text_color(rgb(GOLD_LIGHT))
                .shadow(glow(GOLD, hover))
        }
    })
}

/// The search row: the «Поиск» plate -- the tour's Search stop -- taking the width the selects
/// leave, and on its right which sellers the search covers (EE2's Online toggle / PoE Overlay
/// II's "Instant Buyout" dropdown) and what currency their prices must be in (EE2's price
/// filter). The choices name themselves, the tooltips name the selects; a press steps a select to
/// its next choice and searches again. On a narrow panel the selects wrap under the plate.
pub(super) fn render_search_row(
    state: &PriceCheckApp,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let sellers = match state.listing_status {
        ListingStatus::Securable => tr!("Instant Buyout"),
        ListingStatus::Available => tr!("Buyout or In Person"),
        ListingStatus::Online => tr!("In Person"),
        ListingStatus::OnlineLeague => tr!("In Person (Online in League)"),
        ListingStatus::Any => tr!("Any"),
    };
    // Currencies by their icons, as everywhere in the panel.
    let icon = |id: &str| currency_img(state.currency_icon(id), 14.);
    let currency = div().flex().items_center().gap(rems_from_px(3.));
    let currency = match state.price_currency {
        PriceCurrency::Any => currency.child(tr!("Any currency")),
        PriceCurrency::ExaltedOrDivine => currency
            .children(icon("exalted"))
            .child(tr!("or"))
            .children(icon("divine")),
        PriceCurrency::Exalted => currency.child(tr!("Only")).children(icon("exalted")),
        PriceCurrency::Divine => currency.child(tr!("Only")).children(icon("divine")),
        PriceCurrency::Chaos => currency.child(tr!("Only")).children(icon("chaos")),
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(rems_from_px(8.))
        .mt(rems_from_px(10.))
        .child(
            div()
                .flex_1()
                .min_w(rems_from_px(SEARCH_MIN_WIDTH))
                .child(tour::spot(Stop::Search, render_search_button(state, cx))),
        )
        // The two selects keep together when the row wraps.
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rems_from_px(8.))
                .min_w_0()
                .child(stepping_select(
                    "sellers",
                    sellers.into_any_element(),
                    tr!(
                        "Sellers: Instant Buyout — buy at once, In Person — agree on the trade in \
                         the game, Any — offline sellers too. Click to change; the search runs \
                         again."
                    ),
                    PriceCheckApp::cycle_listing_status,
                    cx,
                ))
                .child(stepping_select(
                    "currency",
                    currency.into_any_element(),
                    tr!(
                        "Price: the currency a listing's price must be in. Click to change; the \
                         search runs again."
                    ),
                    PriceCheckApp::cycle_price_currency,
                    cx,
                )),
        )
}

/// A select showing `value` that a press steps to its next choice (`step`), saying on hover what
/// it is and does.
fn stepping_select(
    key: &'static str,
    value: AnyElement,
    hint: &'static str,
    step: fn(&mut PriceCheckApp, &mut Context<PriceCheckApp>),
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    div()
        .id(key)
        .flex()
        .min_w_0()
        .tooltip(hints::hint(hint))
        .child(select(
            "select",
            value,
            true,
            cx.listener(move |view, _event: &MouseDownEvent, _window, cx| step(view, cx)),
        ))
}

/// A secondary button: a search, or a change to the rows, the player asks for -- saying on hover
/// what it does (`hint`).
fn action_button(
    key: &'static str,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    press: fn(&mut PriceCheckApp, &mut Context<PriceCheckApp>),
    cx: &Context<PriceCheckApp>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(key)
        .flex_none()
        .tooltip(hints::hint(hint))
        .child(button(
            "button",
            label,
            ButtonKind::Secondary,
            fonts::interface_font(),
            cx.listener(move |view, _event: &MouseDownEvent, _window, cx| press(view, cx)),
        ))
}

/// The pricing outcome: the market card for a Currency Exchange item, otherwise the listings --
/// for a unique poe2scout prices, its price there first, whatever the search says. What the
/// search found down to the listings table's header is one part of the panel (`part`), each
/// listing row another.
pub(super) fn render_results(
    state: &PriceCheckApp,
    placer: &mut Placer,
    cx: &mut App,
) -> gpui::Div {
    let listings = match &state.search {
        SearchState::Matched { rows, .. } => rows.len(),
        _ => 0,
    };
    let mut results = div()
        .flex()
        .flex_col()
        .child(placer.place(Piece::Outcome, cx));
    for index in 0..listings {
        results = results.child(placer.place(Piece::Listing(index), cx));
    }
    results
}

/// What the search found (`render_search_outcome`), under poe2scout's price of a unique.
pub(super) fn render_outcome(
    state: &PriceCheckApp,
    item: &ParsedItem,
    cx: &Context<PriceCheckApp>,
) -> AnyElement {
    let outcome = render_search_outcome(state, item, cx);
    match state.scout_unique_price(item) {
        Some(price) if !matches!(state.search, SearchState::NotSearched) => div()
            .flex()
            .flex_col()
            .child(render_scout_line(state, price))
            .child(outcome)
            .into_any_element(),
        _ => outcome,
    }
}

/// poe2scout's price of a unique, averaged over the trade site's listings: a second opinion
/// beside this item's own search, and the only one when the search fails or finds nothing. A
/// private league's is its public league's, which it names.
fn render_scout_line(state: &PriceCheckApp, (value, unit): (f64, PriceUnit)) -> impl IntoElement {
    div()
        .mt(rems_from_px(12.))
        .flex()
        .items_center()
        .justify_center()
        .gap(rems_from_px(5.))
        .text_color(rgb(TEXT_DIM))
        .child(match state.reference_league_name() {
            Some(league) => tr!("poe2scout price in {league}:", league = league),
            None => tr!("poe2scout price:").to_owned(),
        })
        .child(
            div()
                .text_color(rgb(TEXT))
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("≈ {}", i18n::number(value))),
        )
        .children(currency_img(state.currency_icon(unit.trade_id()), 18.))
}

/// Why an exchange item has no market card: it didn't trade on the exchange in the hours GGG's
/// record covers (a thin league like Standard trades only its busiest items every hour), or the
/// record is out of reach -- said above whatever prices it instead.
fn render_market_gap(state: &PriceCheckApp) -> impl IntoElement {
    let text = match state.market().and_then(|market| market.hours) {
        Some(_) => tr!(
            "Nobody traded this item on the Currency Exchange in {league} in the last hours.",
            league = league_chip::league_name(state.market_league(), state.league_names())
        ),
        None => tr!("GGG's Currency Exchange data is unavailable right now.").to_owned(),
    };
    div()
        .mt(rems_from_px(12.))
        .text_center()
        .text_color(rgb(TEXT_DIM))
        .child(text)
}

/// Asks for the trade listings of an exchange item poe2scout priced
/// (`PriceCheckApp::search_listings`): each search spends the trade site's per-IP budget, so
/// they come only on request.
fn render_listings_button(cx: &Context<PriceCheckApp>) -> impl IntoElement {
    action_button(
        "listings-on-trade-site",
        tr!("Trade site listings"),
        tr!(
            "Find this item's listings on the trade site. Each search spends part of the site's \
             request limit."
        ),
        PriceCheckApp::search_listings,
        cx,
    )
    .mt(rems_from_px(10.))
}

/// The edge of the likeliest unique's art in the question the art left open, and of the others'.
const QUESTION_ART: f32 = 72.;
const OTHER_ART: f32 = 40.;

/// The question an unidentified unique's art left open (`Recognition::Asking`): the likeliest of
/// its base's uniques big, with a yes, and the others small after it, the likelier first -- a
/// click on any searches for that one's unidentified listings.
fn render_unique_question(
    choice: &UniqueChoice,
    order: &[usize],
    cx: &Context<PriceCheckApp>,
) -> AnyElement {
    let art = |name: &str, size: f32| {
        let url = item_refs::lookup(RefKind::Unique, name).and_then(|found| found.icon_url());
        match url {
            Some(url) => img(url)
                .flex_none()
                .size(rems_from_px(size))
                .into_any_element(),
            None => div()
                .flex_none()
                .size(rems_from_px(size))
                .border_1()
                .border_color(rgb(BORDER_ROW))
                .into_any_element(),
        }
    };
    let Some((&likeliest, others)) = order.split_first() else {
        return div().into_any_element();
    };
    let name = &choice.names[likeliest];
    div()
        .mt(rems_from_px(12.))
        .flex()
        .flex_col()
        .gap(rems_from_px(8.))
        .child(
            div()
                .text_color(rgb(TEXT_WARNING))
                .child(tr!("Not sure which unique this is.")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(12.))
                .child(art(name, QUESTION_ART))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(rems_from_px(6.))
                        .child(tr!("Is it {name}?", name = name))
                        .child(action_button(
                            "unique-yes",
                            tr!("Yes"),
                            tr!("Search for this unique's unidentified listings."),
                            PriceCheckApp::confirm_unique,
                            cx,
                        )),
                ),
        )
        .when(!others.is_empty(), |this| {
            this.child(
                div()
                    .text_color(rgb(TEXT_DIM))
                    .child(tr!("Or one of these:")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(rems_from_px(6.))
                    .children(others.iter().map(|&at| {
                        let name = choice.names[at].clone();
                        div()
                            .id(("unique-other", at))
                            .flex_none()
                            .p(rems_from_px(2.))
                            .border_1()
                            .border_color(rgb(BORDER_ROW))
                            .rounded(rems_from_px(CONTROL_RADIUS))
                            .hover(|style| style.border_color(rgb(BORDER_GOLD)))
                            .cursor_pointer()
                            .tooltip(hints::hint(name.clone()))
                            .child(art(&name, OTHER_ART))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |view, _event: &MouseDownEvent, _, cx| {
                                    view.choose_unique(at, cx);
                                }),
                            )
                    })),
            )
        })
        .into_any_element()
}

/// What the search found, or how it's going -- for listings, down to the table's header: each row
/// is a part of the panel of its own (`render_listing`).
fn render_search_outcome(
    state: &PriceCheckApp,
    item: &ParsedItem,
    cx: &Context<PriceCheckApp>,
) -> AnyElement {
    let status = |text: SharedString, color: u32| {
        div()
            .mt(rems_from_px(12.))
            .text_color(rgb(color))
            .child(text)
            .into_any_element()
    };
    // An unidentified unique's search waits for which one it is: its art, or the player's pick.
    if let Some(choice) = state
        .unique
        .as_ref()
        .filter(|choice| choice.picked.is_none())
    {
        match &choice.recognition {
            Recognition::Looking => {
                return status(
                    tr!("Telling which unique it is by its art…").into(),
                    TEXT_DIM,
                );
            }
            Recognition::Asking(order) => return render_unique_question(choice, order, cx),
            Recognition::Told | Recognition::Picked => {}
        }
    }
    match &state.search {
        SearchState::NotSearched => div().into_any_element(),
        SearchState::Searching if state.priced_by_market => {
            status(tr!("Loading exchange prices…").into(), TEXT_DIM)
        }
        SearchState::Searching => status(tr!("Searching…").into(), TEXT_DIM),
        SearchState::RateLimiting { wait_secs, sign_in } => render_limited(
            tr!(
                "Trade API request limit — waiting {secs}s…",
                secs = wait_secs
            ),
            TEXT_DIM,
            *sign_in,
            cx,
        )
        .into_any_element(),
        SearchState::Failed(failure @ SearchFailure::Paused { sign_in, .. }) => {
            render_limited(failure.message(), TEXT_WARNING, *sign_in, cx).into_any_element()
        }
        SearchState::Failed(
            failure @ SearchFailure::TooComplex {
                weighted_sums: true,
                ..
            },
        ) => render_sums_refused(failure, cx).into_any_element(),
        SearchState::Failed(
            failure @ SearchFailure::TooComplex {
                signed_in: false, ..
            },
        ) => div()
            .mt(rems_from_px(12.))
            .flex()
            .flex_col()
            .items_center()
            .gap(rems_from_px(8.))
            .child(
                div()
                    .text_center()
                    .text_color(rgb(TEXT_WARNING))
                    .child(failure.message()),
            )
            .child(sign_in_button(whole_search_hint(), cx))
            .children(sign_in_problem(cx))
            .into_any_element(),
        SearchState::Failed(failure) => status(failure.message().into(), TEXT_WARNING),
        SearchState::Empty { .. } if state.priced_by_market => div()
            .flex()
            .flex_col()
            .child(render_market_gap(state))
            .child(status(
                tr!("No listings on the trade site").into(),
                TEXT_DIM,
            ))
            .into_any_element(),
        SearchState::Empty { relaxed } => {
            render_nothing_found(state, *relaxed, cx).into_any_element()
        }
        SearchState::Market(price) => match state.market() {
            Some(market) => render_market_card(state, item, market, price).into_any_element(),
            None => status(tr!("Loading exchange prices…").into(), TEXT_DIM),
        },
        SearchState::Scouted { value, unit } => div()
            .flex()
            .flex_col()
            .items_center()
            .child(render_market_gap(state))
            .child(render_scout_line(state, (*value, *unit)))
            .child(render_listings_button(cx))
            .into_any_element(),
        SearchState::Matched {
            total,
            trade_url,
            relaxed,
            cheaper_further_down,
            left_out,
            ..
        } => div()
            .flex()
            .flex_col()
            .pt(rems_from_px(12.))
            .children(render_lighter_note(state, left_out, cx))
            .children(
                state
                    .priced_by_market
                    .then(|| div().mb(rems_from_px(8.)).child(render_market_gap(state))),
            )
            .children(relaxed.map(|(least, of)| {
                div()
                    .mb(rems_from_px(8.))
                    .text_center()
                    .text_color(rgb(TIER_TOP))
                    .child(tr!(
                        "No exact matches — showing items with at least {least} of {of} selected \
                         stats",
                        least = least,
                        of = of
                    ))
            }))
            .child(render_matched_line(
                *total,
                trade_url.clone(),
                *cheaper_further_down,
            ))
            .child(render_table_head(state, cx))
            .into_any_element(),
    }
}

/// «Ничего не найдено» (`Nothing found`), and the broader searches the player can ask for from
/// there, each one search spent only on the press (PoE Overlay II has no automatic one either):
/// the same rows at minimums 10 % below the rolls (`PriceCheckApp::choose_profile`), unless that's
/// the profile already, and listings with all the checked stat rows but one
/// (`PriceCheckApp::search_one_fewer`), unless this was that search (`relaxed`: it asked for `.0`
/// of `.1`).
fn render_nothing_found(
    state: &PriceCheckApp,
    relaxed: Option<(u32, u32)>,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let text = match relaxed {
        Some((least, of)) => tr!(
            "Nothing found — not even with {least} of {of} selected stats",
            least = least,
            of = of
        ),
        None => tr!("Nothing found").to_owned(),
    };
    let broad = state
        .profile
        .is_some_and(|profile| profile != SearchProfile::Broad);
    let one_fewer = state
        .profile
        .filter(|_| relaxed.is_none())
        .and_then(|_| trade_client::one_fewer_match(&state.filters));
    let in_person = state.listing_status.widened().is_some();
    div()
        .mt(rems_from_px(12.))
        .flex()
        .flex_col()
        .items_center()
        .gap(rems_from_px(8.))
        .child(div().text_center().text_color(rgb(TEXT_DIM)).child(text))
        .when(broad || one_fewer.is_some() || in_person, |this| {
            this.child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(rems_from_px(8.))
                    .when(broad, |this| {
                        this.child(action_button(
                            "nothing-found-broad",
                            profile_label(SearchProfile::Broad),
                            tr!(
                                "Search the same checked stats with minimums 10% below your \
                                 rolls. One search on the trade site."
                            ),
                            |view, cx| view.choose_profile(SearchProfile::Broad, cx),
                            cx,
                        ))
                    })
                    .children(one_fewer.map(|(least, of)| {
                        action_button(
                            "nothing-found-one-fewer",
                            tr!("Match {least} of {of}", least = least, of = of),
                            tr!(
                                "Search for listings with at least {least} of {of} checked \
                                 modifiers; checked item properties such as defences and the \
                                 “sum” rows stay required. One search on the trade site.",
                                least = least,
                                of = of
                            ),
                            PriceCheckApp::search_one_fewer,
                            cx,
                        )
                    }))
                    .when(in_person, |this| {
                        this.child(action_button(
                            "nothing-found-in-person",
                            tr!("Buyout or In Person"),
                            tr!(
                                "Search this item among sellers in person too, not only instant \
                                 buyouts. One search on the trade site."
                            ),
                            PriceCheckApp::search_in_person_too,
                            cx,
                        ))
                    }),
            )
        })
}

/// The site refused a weighted sum, which it takes only from a signed-in account: why, and the two
/// ways on -- the same item searched without the sums (one search), or signing in again.
fn render_sums_refused(failure: &SearchFailure, cx: &Context<PriceCheckApp>) -> impl IntoElement {
    div()
        .mt(rems_from_px(12.))
        .flex()
        .flex_col()
        .items_center()
        .gap(rems_from_px(8.))
        .child(
            div()
                .text_center()
                .text_color(rgb(TEXT_WARNING))
                .child(failure.message()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(rems_from_px(8.))
                .child(action_button(
                    "sums-refused-without",
                    tr!("Search without sums"),
                    tr!(
                        "Check the item again without the “sum” rows: their mods are searched one \
                         by one. One search on the trade site."
                    ),
                    PriceCheckApp::search_without_sums,
                    cx,
                ))
                .child(sign_in_button(
                    tr!("Opens the pathofexile.com sign-in page. The sums work once you're in."),
                    cx,
                )),
        )
        .children(sign_in_problem(cx))
}

/// Over listings a simpler search found: what it left out for the trade site to take it
/// (`lighter_note`), and -- for a player who isn't signed in -- the way to the whole search, which
/// goes out by itself once they are (`PriceCheckApp::search_again_signed_in`). Nothing over a
/// search that lost nothing.
fn render_lighter_note(
    state: &PriceCheckApp,
    left_out: &[LeftOut],
    cx: &Context<PriceCheckApp>,
) -> Option<impl IntoElement> {
    let signed_in = crate::session::held(cx);
    let site = state.trade_site();
    let note = lighter_note::text(left_out, signed_in, |row| {
        Some(stat_text(state.filters.get(row)?, site).0)
    })?;
    let button = (!signed_in).then(|| sign_in_button(whole_search_hint(), cx));
    Some(render_sign_in_note(note, button, cx).mb(rems_from_px(10.)))
}

/// A search the trade site's limits hold back (`text`: for how long) -- and, where a signed-in
/// player would have more room in them, the way there: the search then goes out by itself
/// (`PriceCheckApp::search_again_signed_in`).
fn render_limited(
    text: String,
    color: u32,
    sign_in: bool,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let offer = (sign_in && !crate::session::held(cx)).then(|| {
        let hint = tr!(
            "Opens the pathofexile.com sign-in page. Once you're in, this search goes on by itself."
        );
        render_sign_in_note(
            tr!("The trade site lets signed-in players search twice as much.").to_owned(),
            Some(sign_in_button(hint, cx)),
            cx,
        )
    });
    div()
        .mt(rems_from_px(12.))
        .flex()
        .flex_col()
        .gap(rems_from_px(10.))
        .child(div().text_color(rgb(color)).child(text))
        .children(offer)
}

/// What the trade site doesn't give a player who isn't signed in, with the button that signs in
/// beside it, and under it why the last sign-in didn't finish.
fn render_sign_in_note(note: String, button: Option<impl IntoElement>, cx: &App) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems_from_px(13.))
                .line_height(rems_from_px(18.))
                .text_color(rgb(TEXT_NOTE))
                .child(note)
                .children(sign_in_problem(cx)),
        )
        .children(button)
}

/// «Войти» in the panel; `hint` says on hover what the check gains by it.
fn sign_in_button(hint: &'static str, cx: &Context<PriceCheckApp>) -> impl IntoElement + use<> {
    action_button(
        "sign-in",
        tr!("Sign in"),
        hint,
        |_, cx| crate::login::open(cx),
        cx,
    )
}

/// The hint of «Войти» where only signing in lets the trade site take the whole search.
fn whole_search_hint() -> &'static str {
    tr!(
        "Opens the pathofexile.com sign-in page. The trade site takes more complex searches \
         from a signed-in account: once you're in, this one goes out again whole."
    )
}

/// Why the sign-in the panel offered didn't finish, as the settings say it.
fn sign_in_problem(cx: &App) -> Option<AnyElement> {
    crate::login::problem(cx).map(login_problem)
}

/// The results' header: how many the search found, and the trade site link -- and under them, in
/// dim words, that cheaper listings in exalted or divine may be further down when the trade
/// site's own rates have hidden them (`results_sort::cheaper_may_be_further_down`), with what to
/// do about it: choose Exalted or Divine in the price currency beside Search. Nothing otherwise.
fn render_matched_line(
    total: u64,
    trade_url: String,
    cheaper_further_down: bool,
) -> impl IntoElement {
    let host = trade_url
        .split('/')
        .nth(2)
        .unwrap_or("pathofexile.com")
        .to_owned();
    let note = cheaper_further_down.then(|| {
        tr!(
            "Cheaper ones may be further down: the trade site compares currencies at its own \
             rates. Choose Exalted or Divine in the price currency beside Search to look"
        )
        .to_owned()
    });
    div()
        .flex()
        .flex_col()
        .gap(rems_from_px(2.))
        .pb(rems_from_px(6.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(rems_from_px(8.))
                .child(
                    div()
                        .flex()
                        .gap(rems_from_px(4.))
                        .child(div().text_color(rgb(TEXT_DIM)).child(tr!("Found:")))
                        .child(i18n::integer(total)),
                )
                .child(render_link(
                    format!("{host}/trade ↗"),
                    trade_url,
                    UsageCount::LinkTrade,
                )),
        )
        .children(note.map(|note| {
            div()
                .text_size(rems_from_px(12.))
                .text_color(rgb(TEXT_DIM))
                .child(note)
        }))
}

/// A text link opened in the default browser via GPUI's own `App::open_url`: its press is one use
/// of `count`, the link it is (`usage`). The only place a panel link opens, so each is counted
/// once.
pub(super) fn render_link(
    label: impl Into<SharedString>,
    url: String,
    count: UsageCount,
) -> impl IntoElement {
    let label = label.into();
    link(
        label.clone(),
        label,
        move |_event: &MouseDownEvent, _window, cx: &mut App| {
            usage::count(count);
            cx.open_url(&url);
        },
    )
}

/// The header of EE2's results table, plus the seller column -- which the player can turn off;
/// the space then stays empty so the dates keep their place. Price, item level and listed time are
/// buttons that sort the table (`sort_header`); the seller's names have no order to sort by.
fn render_table_head(state: &PriceCheckApp, cx: &Context<PriceCheckApp>) -> impl IntoElement {
    let show_seller = state.settings.show_seller_column;
    let sort = state.results_sort;
    table_row()
        .h(rems_from_px(22.))
        .border_b_1()
        .border_color(rgb(BORDER_GOLD))
        .text_size(rems_from_px(11.))
        .text_color(rgb(TEXT_MUTED))
        .child(sort_header(
            price_cell(),
            SortColumn::Price,
            tr!("Price"),
            sort,
            cx,
        ))
        .child(sort_header(
            level_cell(),
            SortColumn::ItemLevel,
            tr!("iLvl"),
            sort,
            cx,
        ))
        .child(seller_cell().when(show_seller, |this| this.child(tr!("Seller"))))
        .child(sort_header(
            listed_cell(),
            SortColumn::Listed,
            tr!("Listed"),
            sort,
            cx,
        ))
}

/// The header of a sortable column, in `cell` -- its width, and which edge its text sits at: a
/// press sorts the table by the column (`PriceCheckApp::sort_results_by`), and while the table is
/// sorted by it a gold arrow after the label shows the direction (`ResultsSort::arrow`). The label
/// warms under the pointer, as a link does.
fn sort_header(
    cell: gpui::Div,
    column: SortColumn,
    label: &'static str,
    sort: ResultsSort,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let key = match column {
        SortColumn::Price => "sort-price",
        SortColumn::ItemLevel => "sort-level",
        SortColumn::Listed => "sort-listed",
    };
    let header = cell
        .id(key)
        .flex()
        .items_center()
        // A number column's text sits at the cell's right edge, as the numbers under it do.
        .when(column != SortColumn::Price, |this| this.justify_end())
        .gap(rems_from_px(2.))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                view.sort_results_by(column, cx);
            }),
        )
        .child(label)
        .children(sort.arrow(column).map(|arrow| {
            div()
                .flex_none()
                .text_size(rems_from_px(9.))
                .text_color(rgb(GOLD))
                .child(arrow)
        }));
    ease_hover(key, header, |header, hover| {
        header.text_color(rgb(blend(TEXT_MUTED, GOLD_LIGHT, hover)))
    })
}

/// The row at place `index` of EE2's results table (`SearchState::Matched::order`), with the
/// seller and the currency icons PoE Overlay II shows; a row lights up under the pointer. A seller
/// who sells in person gets a ✉: clicking the row copies the whisper for the game's chat. For a
/// signed-in player a row whose fetch carried the trade site's token ends its seller cell with the
/// site's own button -- travel to the seller's hideout, a whisper to the seller -- and once pressed
/// says how far the press came (`listing_action_note`). Hovering a row shows the listed item as
/// the game's tooltip draws it (`ListingTooltip`); after a relaxed search (at least so many of the
/// checked stat rows) each row says how many it has. `None` for a place the listings shown now
/// don't have.
pub(super) fn render_listing(
    state: &PriceCheckApp,
    index: usize,
    cx: &Context<PriceCheckApp>,
) -> Option<AnyElement> {
    let SearchState::Matched {
        rows,
        order,
        relaxed,
        left_out,
        ..
    } = &state.search
    else {
        return None;
    };
    let row = rows.get(*order.get(index)?)?;
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    let show_seller = state.settings.show_seller_column;
    // The stats the search asks for, for the row's tooltip to check the listing against.
    let wanted: Rc<[WantedStat]> = WantedStat::from_filters(&state.filters).into();
    // Pseudo totals and free slots count toward a relaxed search too, but no listed mod shows
    // them: the rows' counts only add up to the banner's when every searched row is a mod's. The
    // same for checked rows a simpler search left out: a listing may have them all the same.
    let rows_left_out = left_out.iter().any(|part| matches!(part, LeftOut::Row(_)));
    let counted = if rows_left_out {
        Some(trade_client::enabled_stat_rows(&state.filters))
    } else {
        relaxed.map(|(_, of)| of)
    };
    let count_matches = counted.is_some_and(|of| of as usize == wanted.len());
    let last = rows.len().saturating_sub(1);
    // The trade site's buttons are the signed-in player's: the tokens are the account's, and the
    // site acts through its session.
    let signed_in = crate::session::held(cx);
    let listed = relative_time::listed_ago(&row.indexed, now_unix).unwrap_or_default();
    let action = row.action.as_ref().filter(|_| signed_in);
    let pressed = action.and_then(|_| state.listing_action_state(&row.id));
    // A note in the seller's cell, over the listed-time column too, as neither fits the
    // seller's alone: for a few seconds after a click that the whisper is on the
    // clipboard, and after a press of the row's button how far it came.
    let note = if state.whisper_copied(&row.id) {
        Some(RowNote {
            text: tr!("✓ copied — paste it into the chat").into(),
            color: PRICE_RISE,
            hint: None,
        })
    } else {
        action
            .zip(pressed)
            .map(|(action, pressed)| listing_action_note(action.kind, pressed))
    };
    let button = action
        .filter(|_| pressed.is_none_or(ActionState::pressable))
        .map(|action| {
            let anyway = pressed == Some(&ActionState::Answered(Outcome::InDemand));
            listing_action_button(index, &row.id, action.kind, anyway, cx)
        });
    let noted = note.is_some();
    let (seller, seller_color, seller_hint): (SharedString, u32, Option<SharedString>) = match note
    {
        Some(note) => (note.text, note.color, note.hint),
        None => {
            let seller = match (&row.whisper, show_seller) {
                (Some(_), true) => format!("✉ {}", row.account_name).into(),
                (Some(_), false) => "✉".into(),
                (None, true) => row.account_name.clone().into(),
                (None, false) => SharedString::default(),
            };
            (seller, TEXT_DIM, None)
        }
    };
    let tooltip = listing_tooltip(state, row, wanted.clone());
    let matched = count_matches
        .then(|| listing_match::matched_count(&row.item.mods, &wanted))
        .flatten()
        .filter(|_| !noted);
    let element = table_row()
        .id(("listing", index))
        .h(rems_from_px(LISTING_ROW_HEIGHT))
        .when(index < last, |this| {
            this.border_b_1().border_color(rgb(BORDER_ROW))
        })
        .tooltip(tooltip)
        .when_some(row.whisper.clone(), |this, whisper| {
            let id = row.id.clone();
            this.cursor_pointer().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                    view.copy_whisper(&id, whisper.clone(), cx);
                }),
            )
        })
        .child(render_price(state, row))
        .child(
            level_cell().text_color(rgb(TEXT_DIM)).child(
                // Gems and currency list item level 0: nothing to show.
                row.item
                    .item_level
                    .filter(|&level| level > 0)
                    .map(|level| level.to_string())
                    .unwrap_or_default(),
            ),
        )
        .child(
            seller_cell()
                .flex()
                .items_center()
                .gap(rems_from_px(6.))
                .text_size(rems_from_px(12.))
                .text_color(rgb(seller_color))
                .child(
                    div()
                        .id(("listing-note", index))
                        .min_w_0()
                        .truncate()
                        .when_some(seller_hint, |this, hint| this.tooltip(hints::hint(hint)))
                        .child(seller),
                )
                .children(matched.map(|(has, of)| {
                    div()
                        .flex_none()
                        .text_color(rgb(if has == of { PRICE_RISE } else { TEXT_MUTED }))
                        .child(format!("{has}/{of}"))
                }))
                .children(button),
        )
        .when(!noted, |this| {
            this.child(
                listed_cell()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(rems_from_px(5.))
                    .text_size(rems_from_px(12.))
                    .text_color(rgb(TEXT_DIM))
                    .child(status_dot(row))
                    .child(listed),
            )
        });
    let listing = ease_hover(("listing", index), element, |row, hover| {
        row.bg(alpha(GOLD, 0.07 * hover))
            .shadow(inner_glow(GOLD, hover))
    });
    Some(listing.into_any_element())
}

/// What a row says in place of its seller and listed time while it has news, in its colour, with
/// more to it on hover where there is more.
struct RowNote {
    text: SharedString,
    color: u32,
    hint: Option<SharedString>,
}

/// How far the press of a row's trade-site button came (`PriceCheckApp::press_listing_action`):
/// sent, what the site did -- the game's own words for a travel -- or why not, and what to do
/// about it. The site's own words, when it gave any, on hover.
fn listing_action_note(kind: Action, pressed: &ActionState) -> RowNote {
    let (text, color, hint): (SharedString, u32, Option<SharedString>) = match pressed {
        ActionState::Sending => (tr!("Sending…").into(), TEXT_DIM, None),
        ActionState::Lapsed => (
            tr!("✗ Expired — search again").into(),
            TEXT_WARNING,
            Some(
                tr!(
                    "The trade site takes a listing's buttons for a few minutes after the search. \
                     Search again for fresh ones."
                )
                .into(),
            ),
        ),
        ActionState::Answered(outcome) => match outcome {
            Outcome::Done => {
                let done = match kind {
                    Action::Travel => tr!("✓ Teleporting to the seller's hideout"),
                    Action::Whisper => tr!("✓ Whisper sent"),
                };
                (done.into(), PRICE_RISE, None)
            }
            Outcome::InDemand => (tr!("In demand").into(), MARK_WARNING, None),
            Outcome::Gone(said) => {
                let gone = match kind {
                    Action::Travel => tr!("✗ The listing is gone — search again"),
                    Action::Whisper => tr!("✗ The seller is gone — search again"),
                };
                let said = said
                    .as_ref()
                    .map(|said| tr!("The trade site said: {message}", message = said).into());
                (gone.into(), TEXT_WARNING, said)
            }
            Outcome::SignedOut => (
                tr!("✗ Sign in again: settings, “Account”").into(),
                TEXT_WARNING,
                None,
            ),
            Outcome::RateLimited(secs) => {
                let when = match secs {
                    Some(secs) => tr!("in {wait}", wait = i18n::duration_secs(*secs)),
                    None => tr!("a little later").to_owned(),
                };
                (
                    tr!("Request limit — {when}", when = when).into(),
                    TEXT_DIM,
                    None,
                )
            }
            Outcome::NoAnswer => (tr!("✗ No answer from the site").into(), TEXT_WARNING, None),
        },
    };
    RowNote { text, color, hint }
}

/// A row's trade-site button -- «В убежище» on an instant buyout, «Написать» for a seller in
/// person, «Всё равно» once the site said the item is in demand -- saying on hover what the site
/// will do. Its press is its own: a whisper row's click beneath it copies the whisper.
fn listing_action_button(
    index: usize,
    id: &str,
    kind: Action,
    anyway: bool,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let (label, hint) = match (kind, anyway) {
        (_, true) => (
            tr!("Anyway"),
            tr!(
                "The trade site says the item is already in demand. Press to travel to the \
                 seller's hideout anyway."
            ),
        ),
        (Action::Travel, false) => (
            tr!("To hideout"),
            tr!(
                "Travel to Hideout, as on the trade site: the site takes your character in the \
                 game to the seller's hideout to buy the item."
            ),
        ),
        (Action::Whisper, false) => (
            tr!("Whisper"),
            tr!(
                "Direct Whisper, as on the trade site: the site sends the seller this listing's \
                 whisper from your character in the game."
            ),
        ),
    };
    let id = id.to_owned();
    div()
        .id(("listing-action", index))
        .flex_none()
        .tooltip(hints::hint(hint))
        .child(small_button(
            "button",
            label,
            ButtonKind::Secondary,
            fonts::interface_font(),
            cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                // The button's press only: a whisper row's own click copies the whisper.
                cx.stop_propagation();
                view.press_listing_action(&id, cx);
            }),
        ))
}

/// «от 200» (`at least 200`), «до 5», `200–250`: the bounds a roll fell short of.
fn bounds_text(min: Option<f64>, max: Option<f64>) -> String {
    match (min, max) {
        (Some(min), Some(max)) => format!("{}–{}", format_value(min), format_value(max)),
        (Some(min), None) => tr!("at least {value}", value = format_value(min)),
        (None, Some(max)) => tr!("at most {value}", value = format_value(max)),
        (None, None) => String::new(),
    }
}

/// A results row's tooltip: the listed item's card (`ui::item_card`), its mods whose stat the
/// search asks for marked met or short (`listing_match::assess`), and at the card's foot the
/// asked-for stats the item lacks -- which a relaxed search lets through -- and what the row's
/// price marker means.
struct ListingTooltip(ItemCard);

/// The builder `tooltip` takes for `row`. The card is made when the tooltip opens, not for every
/// row each frame: a row keeps only its item's handle and the search's stats.
fn listing_tooltip(
    state: &PriceCheckApp,
    row: &ListingRow,
    wanted: Rc<[WantedStat]>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let item = row.item.clone();
    let site = state.trade_site();
    let price = card_price(state, row);
    let marker = marker_note(row);
    move |_window, cx| {
        let card = ItemCard::new(&item, site, Some(price.clone()), |listed| {
            mod_mark(listed, &wanted)
        })
        .with_notes(listing_notes(&item, &wanted, marker.clone()));
        cx.new(|_| ListingTooltip(card)).into()
    }
}

/// How `listed` stands against the stats `wanted`, as the card marks it.
fn mod_mark(listed: &ListedMod, wanted: &[WantedStat]) -> ModMark {
    match listing_match::assess(listed, wanted) {
        Asked::No => ModMark::None,
        Asked::Met => ModMark::Met,
        Asked::Short { min, max } => {
            ModMark::Short(tr!("needs {bounds}", bounds = bounds_text(min, max)))
        }
    }
}

/// The card's notes on the listing: the stats `wanted` the item has no mod for -- none when the
/// site gave no stat ids to tell by -- and `marker`, what the mark beside its price means.
fn listing_notes(
    item: &ListedItem,
    wanted: &[WantedStat],
    marker: Option<String>,
) -> Vec<(String, u32)> {
    let missing = listing_match::missing(&item.mods, wanted);
    let mut notes = Vec::with_capacity(missing.len() + 2);
    if !missing.is_empty() {
        notes.push((tr!("Missing from this item:").to_owned(), TEXT_WARNING));
        notes.extend(
            missing
                .into_iter()
                .map(|text| (format!("✗ {text}"), TEXT_WARNING)),
        );
    }
    notes.extend(marker.map(|marker| (marker, TEXT_DIM)));
    notes
}

/// The row's price, for the card's price note: amount and currency icon, as `render_price` shows
/// it.
fn card_price(state: &PriceCheckApp, row: &ListingRow) -> CardPrice {
    let currency = row.price_currency.as_str();
    CardPrice {
        amount: i18n::number(row.price_amount).into(),
        icon: state
            .currency_icon(currency)
            .map(|url| url.to_owned().into()),
        currency_name: state
            .currency_name(currency)
            .unwrap_or(currency)
            .to_owned()
            .into(),
    }
}

/// What the marker `render_price` puts beside a row's price means, if it puts one.
fn marker_note(row: &ListingRow) -> Option<String> {
    if row.listed_times > 2 {
        Some(tr!(
            "× {count}: the seller listed {count} of these at this price",
            count = row.listed_times
        ))
    } else if row.item.note.is_none() {
        Some(
            tr!(
                "?: the price comes from the stash tab's name, not the item's own note — it may \
                 not be real"
            )
            .to_owned(),
        )
    } else {
        None
    }
}

impl Render for ListingTooltip {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        render_item_card(&self.0, window)
    }
}

/// Amount and currency icon (the currency's name where there's no icon), EE2's markers
/// (`TradeItem.vue`): "× N" when the seller listed it several times at this price, otherwise "?"
/// when the price comes from a stash tab's name rather than the item's own note -- likely not a
/// real price -- and, for anything but divines and exalts, what it's worth in those.
fn render_price(state: &PriceCheckApp, row: &ListingRow) -> impl IntoElement {
    let currency = row.price_currency.as_str();
    let icon = currency_img(state.currency_icon(currency), 20.);
    let name = icon
        .is_none()
        .then(|| state.currency_name(currency).unwrap_or(currency).to_owned());
    let equivalent = (!matches!(currency, "divine" | "exalted"))
        .then(|| state.market())
        .flatten()
        .and_then(|market| {
            let divines = row.price_amount * market.value_in_divines(currency)?;
            let (value, unit) = market.in_display_unit(divines);
            Some((format!("≈ {}", i18n::number(value)), unit.trade_id()))
        });
    price_cell()
        .flex()
        .items_center()
        .gap(rems_from_px(4.))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(i18n::number(row.price_amount)),
        )
        .children(icon)
        .children(name.map(|name| {
            div()
                .min_w_0()
                .truncate()
                .text_size(rems_from_px(12.))
                .text_color(rgb(TEXT_DIM))
                .child(name)
        }))
        .map(|this| {
            if row.listed_times > 2 {
                this.child(
                    div()
                        .flex_none()
                        .px(rems_from_px(4.))
                        .rounded(rems_from_px(3.))
                        .bg(alpha(GOLD, 0.18))
                        .text_size(rems_from_px(11.))
                        .text_color(rgb(GOLD_LIGHT))
                        .child(format!("× {}", row.listed_times)),
                )
            } else if row.item.note.is_none() {
                this.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT_MUTED))
                        .child("?"),
                )
            } else {
                this
            }
        })
        .children(equivalent.map(|(text, unit)| {
            div()
                .min_w_0()
                .text_size(rems_from_px(12.))
                .text_color(rgb(TEXT_MUTED))
                .child(amount_in(state, text, unit, 14.))
        }))
}

/// EE2's seller dot (`TradeListing.vue`'s `.account-status`): pink online, orange AFK, red
/// offline. Instant-buyout listings keep the slot empty so the times stay aligned.
fn status_dot(row: &ListingRow) -> impl IntoElement {
    let color = match (row.instant_buyout, row.account_status) {
        (true, _) => None,
        (false, AccountStatus::Online) => Some(STATUS_ONLINE),
        (false, AccountStatus::Afk) => Some(STATUS_AFK),
        (false, AccountStatus::Offline) => Some(STATUS_OFFLINE),
    };
    div()
        .size(rems_from_px(6.))
        .flex_none()
        .rounded_full()
        .when_some(color, |this, color| this.bg(rgb(color)))
}

fn table_row() -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(8.))
        .px(rems_from_px(8.))
}

fn price_cell() -> gpui::Div {
    div().w(rems_from_px(PRICE_COLUMN)).flex_none().truncate()
}

fn level_cell() -> gpui::Div {
    div().w(rems_from_px(LEVEL_COLUMN)).flex_none().text_right()
}

fn seller_cell() -> gpui::Div {
    div().flex_1().min_w_0().truncate()
}

fn listed_cell() -> gpui::Div {
    div()
        .w(rems_from_px(LISTED_COLUMN))
        .flex_none()
        .text_right()
        .truncate()
}
