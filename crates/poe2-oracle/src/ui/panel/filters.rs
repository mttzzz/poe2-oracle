//! The stat filter rows, in the game tooltip's own sections under their diamond headings: each
//! row's first line (checkbox, tier and source badge, the stat with its rolled value, min/max
//! inputs) and, for a checked mod the tier table knows, its roll slider; an unchecked property
//! folded into a chip under its section's rows; and the toggle that unfolds the rows kept out of
//! sight. A mod the item's properties count has no controls and names them instead. Each heading,
//! row, section's chips and the toggle is a part of the panel (`part`).

use std::ops::Range;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Context, CursorStyle, DispatchPhase, FocusHandle,
    FontWeight, HighlightStyle, HitboxBehavior, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, StyledText, Window, canvas, div, fill,
    point, prelude::*, px, quad, rgb, size,
};

use poe2_domain::{ModGeneration, ParsedItem};
use stat_filters::{FilterTag, RollBound, SearchFilter, TierInfo};
use trade_client::TradeSite;

use crate::platform::win32::Win32Overlay;
use crate::price_check::{FilterRowUi, PriceCheckApp};
use crate::roll_slider::{Handle, Slider};
use crate::tr;
use crate::ui::fonts;
use crate::ui::hint as hints;
use crate::ui::style::{
    alpha, check_chip, checkbox, ease_hover, ease_state, ease_value, game_hint, glow, link,
    section_heading, switch_in,
};
use crate::ui::theme::{
    BADGE_DESECRATED_BG, BADGE_DESECRATED_TEXT, BADGE_ENCHANT_BG, BADGE_ENCHANT_TEXT,
    BADGE_FRACTURED_BG, BADGE_INK, BADGE_RUNE_BG, BADGE_RUNE_TEXT, BG_FIELD, BG_PANEL,
    BORDER_FIELD, BORDER_GOLD, GOLD, GOLD_LIGHT, TEXT, TEXT_DIM, TEXT_MUTED, TEXT_VALUE, TIER_TOP,
    blend, rems_from_px,
};

use super::format::format_value;
use super::part::{Piece, Placer};
use super::waystone::{is_waystone, mark_color, render_mark_button, waystone_mark_of};

/// Indent of a filter row's second line: the checkbox plus the gap after it.
const CHECK_COLUMN: f32 = CHECKBOX + ROW_GAP;
/// The checkbox's edge (`style::checkbox`).
const CHECKBOX: f32 = 15.;
const ROW_GAP: f32 = 8.;
/// A row's padding above and below its lines, and the gap between them -- the first line, the
/// roll slider, the note: a one-line row with bounds is 28 px tall, a slider adds 14.
const ROW_PADDING_Y: f32 = 2.;
const LINE_GAP: f32 = 2.;
/// The gap between a section's heading and rows, and the room above its heading.
const ROWS_GAP: f32 = 2.;
const HEADING_ABOVE: f32 = 8.;
/// The gaps between a section's property chips: across, and between their lines.
const CHIP_GAP_X: f32 = 6.;
const CHIP_GAP_Y: f32 = 4.;
const BOUND_INPUT_WIDTH: f32 = 52.;
const BOUND_INPUT_HEIGHT: f32 = 24.;
/// A roll slider: its height, its track's thickness, the thumb's edge and the height of the notch
/// at the item's own roll.
const SLIDER_HEIGHT: f32 = 12.;
const SLIDER_TRACK: f32 = 3.;
const SLIDER_THUMB: f32 = 10.;
const SLIDER_NOTCH: f32 = 9.;

/// The panel's sections, in the game tooltip's own order: base properties, implicits, the prefix
/// and suffix slots (tiers inline, free slots included), anything else (enchants, runes, a
/// unique's fixed mods), then the pseudo totals -- folded, since they repeat what's above.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Section {
    Properties,
    Implicits,
    Prefixes,
    Suffixes,
    Other,
    Totals,
}

/// The sections in the order they're shown.
const SECTIONS: [Section; 6] = [
    Section::Properties,
    Section::Implicits,
    Section::Prefixes,
    Section::Suffixes,
    Section::Other,
    Section::Totals,
];

fn section_of(filter: &SearchFilter) -> Section {
    match (filter.tag, filter.generation) {
        (FilterTag::Property, _) => Section::Properties,
        (FilterTag::Implicit, _) => Section::Implicits,
        (FilterTag::Pseudo, _) => Section::Totals,
        (_, Some(ModGeneration::Prefix)) => Section::Prefixes,
        (_, Some(ModGeneration::Suffix)) => Section::Suffixes,
        _ => Section::Other,
    }
}

/// Whether a row starts folded away: the pseudo totals the search doesn't use, and the rows EE2
/// hides outright (minor DPS shares). Everything the search does use stays in sight.
fn is_folded(filter: &SearchFilter) -> bool {
    match section_of(filter) {
        Section::Totals => !filter.enabled,
        Section::Properties => filter.hidden,
        _ => false,
    }
}

/// Whether a row waits as a chip under its section's rows rather than as a row: an unchecked
/// property the search can use. Checked, it's a row again.
fn is_chip(filter: &SearchFilter) -> bool {
    filter.tag == FilterTag::Property && filter.searchable() && !filter.enabled
}

/// Whether the sections show `trade_id`'s property -- as a row or a chip -- at `value`: the info
/// chip above that would say the same is left out (`nameplate::render_chips`).
pub(super) fn shows_property(state: &PriceCheckApp, trade_id: &str, value: f64) -> bool {
    !state.priced_by_market
        && state.filters.iter().any(|filter| {
            filter.tag == FilterTag::Property
                && (state.show_hidden || !is_folded(filter))
                && filter.trade_ids.first().is_some_and(|id| id == trade_id)
                && filter.roll.as_ref().is_some_and(|roll| roll.value == value)
        })
}

/// The filter rows in their sections, each under its heading and with its unchecked properties
/// folded into chips under its rows, then the toggle that unfolds the rows kept out of sight --
/// each heading, row, chips and the toggle a part of the panel of its own (`part`).
pub(super) fn render_sections(
    state: &PriceCheckApp,
    placer: &mut Placer,
    cx: &mut App,
) -> gpui::Div {
    let mut sections = div().flex().flex_col();
    for section in SECTIONS {
        let (chips, rows) = section_rows(state, section);
        if rows.is_empty() && chips.is_empty() {
            continue;
        }
        let mut shown = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(ROWS_GAP))
            .child(placer.place(Piece::Heading(section), cx));
        for row in rows {
            shown = shown.child(placer.place(Piece::Filter(row), cx));
        }
        if !chips.is_empty() {
            shown = shown.child(placer.place(Piece::PropertyChips(section), cx));
        }
        sections = sections.child(shown);
    }
    if folded_count(state) > 0 {
        sections = sections.child(placer.place(Piece::HiddenToggle, cx));
    }
    sections
}

/// `section`'s filters in sight, as their rows' indices: those folded into chips, and those shown
/// as rows.
fn section_rows(state: &PriceCheckApp, section: Section) -> (Vec<usize>, Vec<usize>) {
    state
        .filters
        .iter()
        .enumerate()
        .filter(|(_, filter)| {
            section_of(filter) == section && (state.show_hidden || !is_folded(filter))
        })
        .map(|(row, _)| row)
        .partition(|&row| is_chip(&state.filters[row]))
}

/// How many rows start folded away (`is_folded`).
fn folded_count(state: &PriceCheckApp) -> usize {
    state
        .filters
        .iter()
        .filter(|filter| is_folded(filter))
        .count()
}

/// `section`'s heading: its name, and for the affix slots how many the item has.
pub(super) fn render_heading(
    state: &PriceCheckApp,
    item: &ParsedItem,
    section: Section,
) -> impl IntoElement {
    let generation_count = |generation| {
        item.mods
            .iter()
            .filter(|modifier| modifier.info.generation == Some(generation))
            .count()
    };
    let title = match section {
        Section::Properties => tr!("Item properties").to_owned(),
        Section::Implicits => tr!("Implicit modifiers").to_owned(),
        Section::Prefixes => tr!(
            "Prefixes · {count}",
            count = generation_count(ModGeneration::Prefix)
        ),
        Section::Suffixes => tr!(
            "Suffixes · {count}",
            count = generation_count(ModGeneration::Suffix)
        ),
        Section::Other => {
            let has_affixes = state
                .filters
                .iter()
                .any(|filter| filter.generation.is_some());
            if has_affixes {
                tr!("Other modifiers")
            } else {
                tr!("Modifiers")
            }
            .to_owned()
        }
        Section::Totals => tr!("Totals (pseudo)").to_owned(),
    };
    div()
        .pt(rems_from_px(HEADING_ABOVE))
        .child(section_heading(fonts::interface_font(), &title))
}

/// Filter row `row` of `item`'s filters (`render_filter_row`); `None` for a row it has no more.
pub(super) fn render_filter(
    state: &PriceCheckApp,
    item: &ParsedItem,
    row: usize,
    window: &Window,
    cx: &Context<PriceCheckApp>,
) -> Option<AnyElement> {
    (row < state.filters.len() && row < state.filter_ui.len())
        .then(|| render_filter_row(state, row, is_waystone(item), window, cx))
}

/// `section`'s unchecked properties as chips (`render_property_chips`), under its rows.
pub(super) fn render_property_chips(
    state: &PriceCheckApp,
    section: Section,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let (chips, _) = section_rows(state, section);
    div()
        .flex()
        .flex_wrap()
        .gap_x(rems_from_px(CHIP_GAP_X))
        .gap_y(rems_from_px(CHIP_GAP_Y))
        .pt(rems_from_px(2.))
        .children(
            chips
                .into_iter()
                .map(|row| render_property_chip(state, row, cx)),
        )
}

/// Unfolds/folds the rows `is_folded` keeps out of sight -- PoE Overlay II's "show N hidden
/// mods", EE2's "Hidden" toggle.
pub(super) fn render_hidden_toggle(
    state: &PriceCheckApp,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let count = folded_count(state);
    let label = if state.show_hidden {
        tr!("▴ Hide totals and minor rows ({count})", count = count)
    } else {
        tr!("▾ Totals and minor rows: {count} more", count = count)
    };
    div()
        .flex()
        .justify_center()
        .py(rems_from_px(4.))
        .child(link(
            "hidden-rows",
            label,
            cx.listener(|view, _event: &MouseDownEvent, _window, cx| {
                view.toggle_show_hidden(cx);
            }),
        ))
}

/// Row `row` of the panel's filters, its first line the checkbox, the tier and -- only for the
/// kinds worth flagging (fractured, desecrated, crafted, rune, enchant, a weighted sum; the
/// section already says prefix/suffix/implicit) -- a badge beside it, then the text and the
/// min/max inputs on the right. The badges stay on the first line however the text wraps. A press
/// anywhere else on the row toggles it, as in EE2, and the row lights up under the pointer. The
/// text dims while the row is out of the search. The tier badge says on hover where the tier sits
/// among its family's (`tier_hint`), and a checked mod the tier table knows gets its roll slider
/// under the text (`render_roll_slider`). A `waystone`'s own modifiers also carry the player's
/// mark, in the mark's colour. A mod the item's properties count has neither checkbox nor inputs:
/// in their place it says which ones do (`render_counted_in`).
fn render_filter_row(
    state: &PriceCheckApp,
    row: usize,
    waystone: bool,
    window: &Window,
    cx: &Context<PriceCheckApp>,
) -> AnyElement {
    let (filter, ui) = (&state.filters[row], &state.filter_ui[row]);
    let site = state.trade_site();
    let mark = waystone.then(|| waystone_mark_of(state, filter)).flatten();
    // A row the search can't use is shown for information only, without the controls that
    // would suggest otherwise.
    let searchable = filter.searchable();
    let counted = !filter.counted_in.is_empty();
    let marked_color = mark.as_ref().and_then(|(_, mark)| *mark).map(mark_color);
    let text: AnyElement = if filter.tag == FilterTag::EmptyAffix {
        div()
            .flex_1()
            .min_w_0()
            .italic()
            .text_color(rgb(TEXT_DIM))
            .child(free_slot_text(filter))
            .into_any_element()
    } else {
        // The row the app makes for the legacies a Mageblood lacks reads in the app's words.
        let line = if filter.none_of {
            StyledText::new(tr!("No other Mage's Legacies"))
        } else {
            stat_line(filter, site)
        };
        // Beside what counts it, the text takes the room it needs and no more.
        let holder = div().min_w_0().when(!counted, |this| this.flex_1());
        ease_state(
            "text",
            filter.enabled,
            holder.child(line),
            move |line, on| {
                line.text_color(rgb(match marked_color {
                    Some(color) => color,
                    None if searchable => blend(TEXT_DIM, TEXT, on),
                    None => TEXT_DIM,
                }))
            },
        )
        .into_any_element()
    };
    let text = if counted {
        // What counts it stands at the row's right end, on a line of its own where the text
        // leaves it no room.
        div()
            .flex()
            .flex_1()
            .flex_wrap()
            .min_w_0()
            .gap_x(rems_from_px(ROW_GAP))
            .child(text)
            .child(render_counted_in(state, filter, cx))
            .into_any_element()
    } else {
        text
    };
    let tier = filter.tier.map(|tier| {
        div()
            .id("tier")
            .flex_none()
            // Its lines are worked out as it opens, not in every frame drawing the row.
            .when_some(filter.tier_info, |this, info| {
                this.tooltip(move |window, cx| {
                    game_hint(fonts::interface_font(), None, tier_hint(&info))(window, cx)
                })
            })
            .child(render_tier(tier))
    });
    let badge = source_badge(filter);
    let badges = (tier.is_some() || badge.is_some() || filter.weighted_sum).then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(4.))
            .pt(rems_from_px(2.))
            .children(tier)
            .children(badge)
            .when(filter.weighted_sum, |this| this.child(weighted_sum_badge()))
    });
    // Only a checked row has one: an unchecked row keeps no room for it.
    let slider = (searchable && filter.enabled)
        .then(|| Slider::of(filter))
        .flatten();
    // An item level past the useful maximum is searched from the maximum
    // (`RollBound::AtLeastCapped`): its minimum box says why it reads less than the row.
    let min_hint = filter.roll.as_ref().and_then(|roll| match roll.bound {
        RollBound::AtLeastCapped(cap) if roll.value > f64::from(cap) => Some(tr!(
            "Above item level {cap} this kind of item unlocks no new modifiers, so the search \
             starts at {cap}.",
            cap = cap
        )),
        _ => None,
    });

    let line = div()
        .flex()
        .items_start()
        .gap(rems_from_px(ROW_GAP))
        // As tall as its neighbours, which have the inputs.
        .when(counted, |this| this.min_h(rems_from_px(BOUND_INPUT_HEIGHT)))
        .child(
            div()
                .flex_none()
                .w(rems_from_px(CHECKBOX))
                .pt(rems_from_px(2.))
                .when(searchable, |this| {
                    this.child(checkbox("check", filter.enabled))
                }),
        )
        .children(badges)
        .child(text)
        .children(mark.map(|(key, mark)| render_mark_button(key, mark, cx)))
        .when(searchable && filter.roll.is_some(), |this| {
            this.child(render_bounds(row, ui, min_hint, window, cx))
        });

    let element = div()
        .id(("filter", row))
        .flex()
        .flex_col()
        .gap(rems_from_px(LINE_GAP))
        .px(rems_from_px(6.))
        .py(rems_from_px(ROW_PADDING_Y))
        .rounded(rems_from_px(4.))
        .when(searchable, |this| {
            this.cursor_pointer().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                    view.toggle_filter(row, cx);
                }),
            )
        })
        .child(line)
        .children(slider.map(|slider| {
            let dragging = state.roll_drag == Some(row);
            render_roll_slider(row, filter, ui, slider, dragging, cx)
        }))
        .when(!searchable && !counted, |this| {
            this.child(
                div()
                    .pl(rems_from_px(CHECK_COLUMN))
                    .text_size(rems_from_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child(tr!("not part of the search")),
            )
        });
    if searchable {
        ease_hover(("filter", row), element, |element, hover| {
            element.bg(alpha(GOLD, 0.04 * hover))
        })
        .into_any_element()
    } else {
        element.into_any_element()
    }
}

/// What a mod row says of the properties whose value counts its stat
/// (`SearchFilter::counted_in`): «учтено в Block: 33%», each property in the words of its own row.
/// The search goes by them, so a press on one checks it, or unchecks it, as a press on its own row
/// or chip does.
fn render_counted_in(
    state: &PriceCheckApp,
    filter: &SearchFilter,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let properties: Vec<usize> = filter
        .counted_in
        .iter()
        .filter_map(|id| {
            state.filters.iter().position(|property| {
                property.tag == FilterTag::Property && property.trade_ids.first() == Some(id)
            })
        })
        .collect();
    let last = properties.len().saturating_sub(1);
    let named = properties.into_iter().enumerate().map(|(at, row)| {
        let property = &state.filters[row];
        let hint = if property.enabled {
            tr!(
                "The modifier is already in this value, so the search goes by the value, not by \
                 the modifier. Click to take the value out of the search."
            )
        } else {
            tr!(
                "The modifier is already in this value, so the search goes by the value, not by \
                 the modifier. Click to add the value to the search."
            )
        };
        let (value, _) = stat_text(property, state.trade_site());
        let name = div()
            .id(("counted-in", at))
            .cursor_pointer()
            .border_b_1()
            .border_dashed()
            .tooltip(hints::hint(hint))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                    view.toggle_filter(row, cx);
                }),
            )
            .child(value);
        div()
            .flex()
            .child(ease_hover(("counted-in", at), name, |name, hover| {
                name.text_color(rgb(blend(GOLD, GOLD_LIGHT, hover)))
                    .border_color(rgb(blend(BORDER_GOLD, GOLD, hover)))
            }))
            .when(at < last, |this| this.child(","))
    });
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .ml_auto()
        .gap_x(rems_from_px(4.))
        .pt(rems_from_px(2.))
        .text_size(rems_from_px(12.))
        .text_color(rgb(TEXT_DIM))
        .child(tr!("counted in"))
        .children(named)
}

/// Row `row`, an unchecked property, folded into a chip under its section's rows: an empty
/// checkbox, then the row's own label and value. A click checks it (`PriceCheckApp::toggle_filter`,
/// as a press on its row would) and it opens as its row, the bounds the profile set from the
/// item's value in its boxes; unchecking the row folds it back.
fn render_property_chip(
    state: &PriceCheckApp,
    row: usize,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    div()
        .id(("property", row))
        .flex_none()
        .tooltip(hints::hint(tr!(
            "Not in the search. Click to add it: its row appears, with bounds from this item's \
             value."
        )))
        .child(check_chip(
            "chip",
            div()
                .text_color(rgb(TEXT_DIM))
                .child(stat_line(&state.filters[row], state.trade_site())),
            cx.listener(move |view, _event: &MouseDownEvent, _window, cx| {
                view.toggle_filter(row, cx);
            }),
        ))
}

/// The tier badge's hint, from the tier table: «Тир 3 из 9» (`Tier 3 of 9`), the bottom of the
/// tier's rolls, every tier's rolls, the item level the tier needs, and the best tier the item's
/// level lets roll.
fn tier_hint(info: &TierInfo) -> Vec<(gpui::SharedString, u32)> {
    let mut lines = Vec::with_capacity(5);
    lines.push((
        tr!(
            "Tier {tier} of {count}",
            tier = info.current,
            count = info.count
        )
        .into(),
        GOLD_LIGHT,
    ));
    if let Some(floor) = info.tier_floor {
        lines.push((
            tr!("This tier: from {value}", value = format_value(floor)).into(),
            TEXT,
        ));
    }
    if let Some((low, high)) = info.range {
        lines.push((
            tr!(
                "All tiers: {low}–{high}",
                low = format_value(low),
                high = format_value(high)
            )
            .into(),
            TEXT_DIM,
        ));
    }
    lines.push((
        tr!("Requires item level {level}", level = info.min_level).into(),
        TEXT_DIM,
    ));
    lines.push((
        tr!(
            "Best tier at this item's level: T{tier}",
            tier = info.best_available
        )
        .into(),
        TEXT_DIM,
    ));
    lines
}

/// A weighted sum's badge: its value adds up the same stat from several of the item's mods, as
/// the trade site sums them for the search -- a total, like the site's own pseudo rows.
fn weighted_sum_badge() -> impl IntoElement {
    div()
        .id("weighted-sum")
        .flex_none()
        .px(rems_from_px(4.))
        .rounded(rems_from_px(3.))
        .border_1()
        .border_color(rgb(BORDER_GOLD))
        .text_size(rems_from_px(11.))
        .line_height(rems_from_px(14.))
        .text_color(rgb(GOLD))
        .tooltip(hints::hint(tr!(
            "Sum: the value adds up this stat from every modifier of the item that has it, and \
             the trade site sums listings the same way."
        )))
        .child(tr!("sum"))
}

/// A checked mod row's roll slider (`roll_slider::Slider`): a track from the lowest roll of the
/// row's family on this kind of item to the highest, a bright notch at the item's own roll, and a
/// round thumb at the row's search bound -- its minimum box, or its maximum where a lower roll is
/// better -- with the part of the track the search admits lit in gold. The tier table gives only
/// the family's range and the item's own tier's floor, not every tier's, so the track isn't cut
/// into tiers. It eases in as its row is checked (`style::switch_in`); an unchecked row has none.
/// Pressing the track puts the thumb there and dragging moves it
/// (`PriceCheckApp::begin_roll_drag`); the bound box follows, and typing in the box -- or a
/// profile, «Минимум тира» -- slides it there. Like a typed bound, it takes effect with the next
/// search.
fn render_roll_slider(
    row: usize,
    filter: &SearchFilter,
    ui: &FilterRowUi,
    slider: Slider,
    dragging: bool,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let bound = match slider.handle {
        Handle::Min => &ui.min_text,
        Handle::Max => &ui.max_text,
    };
    let thumb = slider.handle_fraction(bound.parse::<f64>().ok()) as f32;
    let notch = filter
        .roll
        .as_ref()
        .map(|roll| slider.fraction(roll.value) as f32);
    let view = cx.entity();
    switch_in(
        "slider-in",
        div()
            .id(("roll-slider", row))
            .pl(rems_from_px(CHECK_COLUMN))
            // Worded as it opens, not in every frame drawing the row.
            .tooltip(move |window, cx| hints::hint(slider_hint(slider))(window, cx))
            .child(ease_value(
                "thumb",
                thumb,
                dragging,
                div(),
                move |holder, thumb| {
                    holder.child(slider_track(row, slider.handle, thumb, notch, view.clone()))
                },
            )),
    )
}

/// What a roll slider's tooltip says: its ends, its notch and its thumb.
fn slider_hint(slider: Slider) -> String {
    let (low, high) = (format_value(slider.low), format_value(slider.high));
    match slider.handle {
        Handle::Min => tr!(
            "The ends are this stat's lowest ({low}) and highest ({high}) rolls across all tiers, \
             the bright mark is this item's roll, the circle is the search's minimum.",
            low = low,
            high = high
        ),
        Handle::Max => tr!(
            "The ends are this stat's lowest ({low}) and highest ({high}) rolls across all tiers, \
             the bright mark is this item's roll, the circle is the search's maximum: lower is \
             better here.",
            low = low,
            high = high
        ),
    }
}

/// The slider's painted track and its mouse handling: `thumb` and `notch` are fractions of the
/// track.
fn slider_track(
    row: usize,
    handle: Handle,
    thumb: f32,
    notch: Option<f32>,
    view: gpui::Entity<PriceCheckApp>,
) -> impl IntoElement {
    canvas(
        |bounds, window, _cx| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _cx| {
            let rem_size = window.rem_size();
            let thumb_size = rems_from_px(SLIDER_THUMB).to_pixels(rem_size);
            // The thumb's centre travels between the track's ends, so it never overhangs them.
            let left = bounds.left() + thumb_size / 2.;
            let width = (bounds.size.width - thumb_size).max(px(1.));
            let x_at = move |fraction: f32| left + width * fraction;
            let fraction_at = move |x: Pixels| f64::from((x - left) / width);
            let middle = bounds.center().y;
            let track = rems_from_px(SLIDER_TRACK).to_pixels(rem_size);
            let bar = |from: f32, to: f32| {
                Bounds::new(
                    point(x_at(from), middle - track / 2.),
                    size(x_at(to) - x_at(from), track),
                )
            };
            window.paint_quad(fill(bar(0., 1.), rgb(BORDER_FIELD)).corner_radii(track / 2.));
            let admitted = match handle {
                Handle::Min => (thumb, 1.),
                Handle::Max => (0., thumb),
            };
            window.paint_quad(
                fill(bar(admitted.0, admitted.1), alpha(GOLD, 0.55)).corner_radii(track / 2.),
            );
            if let Some(notch) = notch {
                let height = rems_from_px(SLIDER_NOTCH).to_pixels(rem_size);
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(x_at(notch) - px(1.), middle - height / 2.),
                            size(px(2.), height),
                        ),
                        rgb(GOLD_LIGHT),
                    )
                    .corner_radii(px(1.)),
                );
            }
            let at = Bounds::new(
                point(x_at(thumb) - thumb_size / 2., middle - thumb_size / 2.),
                size(thumb_size, thumb_size),
            );
            window.paint_drop_shadows(at, (thumb_size / 2.).into(), &glow(GOLD, 0.7));
            window.paint_quad(quad(
                at,
                thumb_size / 2.,
                rgb(BG_PANEL),
                px(1.),
                rgb(GOLD_LIGHT),
                BorderStyle::Solid,
            ));

            window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            window.on_mouse_event({
                let view = view.clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        let fraction = fraction_at(event.position.x);
                        view.update(cx, |state, cx| state.begin_roll_drag(row, fraction, cx));
                        cx.stop_propagation();
                    }
                }
            });
            window.on_mouse_event({
                let view = view.clone();
                move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Capture || view.read(cx).roll_drag != Some(row) {
                        return;
                    }
                    // A panel the game keeps in front of can't capture the mouse (only the
                    // foreground window can): a release outside it never arrives, and the next
                    // move without the button ends the drag instead.
                    if event.pressed_button == Some(MouseButton::Left) {
                        let fraction = fraction_at(event.position.x);
                        view.update(cx, |state, cx| state.slide_roll(row, fraction, cx));
                    } else {
                        view.update(cx, |state, cx| state.end_roll_drag(cx));
                    }
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                if phase == DispatchPhase::Capture
                    && event.button == MouseButton::Left
                    && view.read(cx).roll_drag == Some(row)
                {
                    view.update(cx, |state, cx| state.end_roll_drag(cx));
                }
            });
        },
    )
    .w_full()
    .h(rems_from_px(SLIDER_HEIGHT))
}

/// A free affix slot row -- searchable as "at least this many empty prefixes/suffixes", the trade
/// site's `# Empty Prefix Modifiers`.
fn free_slot_text(filter: &SearchFilter) -> String {
    let count = filter.roll.as_ref().map_or(0.0, |roll| roll.value) as u32;
    match (filter.generation, count) {
        (Some(ModGeneration::Prefix), 1) => tr!("Empty prefix").to_owned(),
        (Some(ModGeneration::Prefix), count) => tr!("Empty prefixes: {count}", count = count),
        (_, 1) => tr!("Empty suffix").to_owned(),
        (_, count) => tr!("Empty suffixes: {count}", count = count),
    }
}

/// The stat text with its rolled value written in, and where the value sits -- EE2's
/// `ItemModifierText`: the template's `#` (with any `+`/`-` right before it, the value carries
/// its own sign) becomes the value. A template with several (`Adds # to #`, rolled at the average
/// of its numbers) gets `: ≈value` appended; one with none already spells out its fixed numbers.
pub(super) fn stat_text(filter: &SearchFilter, site: TradeSite) -> (String, Option<Range<usize>>) {
    let template = display_template(filter, site);
    let Some(roll) = &filter.roll else {
        return (template.to_owned(), None);
    };
    let value = format_value(roll.value);
    let pieces: Vec<&str> = template.split('#').collect();
    let mut text = String::with_capacity(template.len() + value.len() + 4);
    let value_range = match pieces.len() {
        1 => return (template.to_owned(), None),
        2 => {
            text.push_str(pieces[0].trim_end_matches(['+', '-']));
            let start = text.len();
            text.push_str(&value);
            let range = start..text.len();
            text.push_str(pieces[1]);
            range
        }
        _ => {
            text.push_str(template);
            text.push_str(": ≈");
            let start = text.len();
            text.push_str(&value);
            start..text.len()
        }
    };
    (text, Some(value_range))
}

/// `stat_text` with the value highlighted.
fn stat_line(filter: &SearchFilter, site: TradeSite) -> StyledText {
    let (text, value_range) = stat_text(filter, site);
    let highlight = HighlightStyle {
        color: Some(rgb(TEXT_VALUE).into()),
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    match value_range {
        Some(range) => StyledText::new(text).with_highlights([(range, highlight)]),
        None => StyledText::new(text),
    }
}

/// `filter.display_text`, except the base-property rows `stat_filters` labels in English: those
/// read in the game's own Russian wording on the Russian site. They follow the item's language,
/// not the interface's: they are the item's own property lines, as its tooltip words them.
fn display_template(filter: &SearchFilter, site: TradeSite) -> &str {
    if filter.tag != FilterTag::Property || site != TradeSite::Russian {
        return &filter.display_text;
    }
    // The game's own Russian wording (`item-parser`'s client strings), and PoE Overlay II's
    // "УВС" for damage per second.
    match filter.display_text.as_str() {
        "Item Level: #" => "Уровень предмета: #",
        "Sockets: #" => "Гнёзда: #",
        "Quality: #%" => "Качество: #%",
        "Armour: #" => "Броня: #",
        "Evasion Rating: #" => "Уклонение: #",
        "Energy Shield: #" => "Энергетический щит: #",
        "Block: #%" => "Шанс блока: #%",
        "Runic Ward: #" => "Рунический барьер: #",
        "Total DPS: #" => "УВС: #",
        "Elemental DPS: #" => "Стихийный УВС: #",
        "Physical DPS: #" => "Физический УВС: #",
        "Attacks per Second: #" => "Атак в секунду: #",
        "Critical Hit Chance: #%" => "Шанс крит. попадания: #%",
        "Reload Time: #" => "Время перезарядки: #",
        "Spirit: #" => "Дух: #",
        "Gem Sockets: #" => "Гнёзда: #",
        "Gem Level: #" => "Уровень камня: #",
        "Area Level: #" => "Уровень области: #",
        "Waystone Tier: #" => "Уровень путевого камня: #",
        "Revives Available: #" => "Доступно возрождений: #",
        "Monster Pack Size: #%" => "Размер групп монстров: #%",
        "Magic Monsters: #%" => "Волшебные монстры: #%",
        "Rare Monsters: #%" => "Редкие монстры: #%",
        "Waystone Drop Chance: #%" => "Шанс выпадения путевого камня: #%",
        "Item Rarity: #%" => "Редкость предметов: #%",
        "Gold Found: #%" => "Найденное золото: #%",
        "Monster Rarity: #%" => "Редкость монстров: #%",
        "Monster Effectiveness: #%" => "Эффективность монстров: #%",
        other => other,
    }
}

/// EE2's coloured source badges (`FilterModifier.vue`'s `.tag-*` classes; the trade site's names
/// of the stat groups) for the kinds that change what an item is worth, saying on hover what the
/// kind is and how the search counts the stat: only as that kind while the row's trade ids are
/// the kind's own (`rune.`, `fractured.`, `enchant.`, `desecrated.`, `crafted.`), whatever its
/// kind once they are `explicit.` -- a fractured or desecrated row's -- and a row of fractured
/// mods only as fractured among fractured listings only (`SearchFilter::fractured_ids`). A row
/// the item's properties count (`SearchFilter::counted_in`) says what the kind is alone. `None`
/// for the plain ones the section header already names.
fn source_badge(filter: &SearchFilter) -> Option<impl IntoElement> {
    let counted = !filter.counted_in.is_empty();
    let any_kind = filter
        .trade_ids
        .first()
        .is_some_and(|id| id.starts_with("explicit."));
    let (label, hint, bg, fg) = match filter.tag {
        FilterTag::Rune => (
            tr!("augment"),
            if counted {
                tr!("Augment: granted by what's socketed in the item.")
            } else {
                tr!(
                    "Augment: granted by what's socketed in the item — the search counts it only \
                     from listings' augments."
                )
            },
            BADGE_RUNE_BG,
            BADGE_RUNE_TEXT,
        ),
        FilterTag::Crafted => (
            tr!("crafted"),
            if counted {
                tr!("Crafted: added by crafting.")
            } else {
                tr!("Crafted: added by crafting — the search counts it only as a crafted modifier.")
            },
            BADGE_RUNE_BG,
            BADGE_RUNE_TEXT,
        ),
        FilterTag::Fractured => (
            tr!("fractured"),
            if counted {
                tr!("Fractured: locked in, it can't be changed or removed.")
            } else if any_kind {
                tr!(
                    "Fractured: locked in, it can't be changed or removed. With Fractured only, \
                     the search counts it only as a fractured modifier; otherwise, the modifier \
                     whatever its kind."
                )
            } else {
                tr!(
                    "Fractured: locked in, it can't be changed or removed — the search counts it \
                     only as a fractured modifier."
                )
            },
            BADGE_FRACTURED_BG,
            BADGE_INK,
        ),
        FilterTag::Enchant => (
            tr!("enchant"),
            if counted {
                tr!("Enchantment: set on the item apart from its modifiers.")
            } else {
                tr!(
                    "Enchantment: set on the item apart from its modifiers — the search counts it \
                     only as an enchantment."
                )
            },
            BADGE_ENCHANT_BG,
            BADGE_ENCHANT_TEXT,
        ),
        FilterTag::Desecrated => (
            tr!("desecrated"),
            if counted {
                tr!("Desecrated: added by desecration.")
            } else if any_kind {
                tr!(
                    "Desecrated: added by desecration. The search counts the modifier whatever its \
                     kind."
                )
            } else {
                tr!(
                    "Desecrated: added by desecration — the search counts it only as a desecrated \
                     modifier."
                )
            },
            BADGE_DESECRATED_BG,
            BADGE_DESECRATED_TEXT,
        ),
        FilterTag::Explicit
        | FilterTag::Implicit
        | FilterTag::Property
        | FilterTag::Pseudo
        | FilterTag::EmptyAffix => return None,
    };
    Some(
        div()
            .id("source")
            .flex_none()
            .px(rems_from_px(4.))
            .rounded(rems_from_px(3.))
            .bg(rgb(bg))
            .text_size(rems_from_px(11.))
            .line_height(rems_from_px(15.))
            .text_color(rgb(fg))
            .tooltip(hints::hint(hint))
            .child(label),
    )
}

/// EE2's tier badge (`FilterModifierTiers.vue`): filled for the top tier, outlined for the
/// second, neutral below that.
fn render_tier(tier: u32) -> impl IntoElement {
    div()
        .flex_none()
        .px(rems_from_px(4.))
        .rounded(rems_from_px(3.))
        .border_1()
        .text_size(rems_from_px(11.))
        .line_height(rems_from_px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|this| match tier {
            1 => this
                .bg(rgb(TIER_TOP))
                .border_color(rgb(TIER_TOP))
                .text_color(rgb(BADGE_INK)),
            2 => this.border_color(rgb(TIER_TOP)).text_color(rgb(TIER_TOP)),
            _ => this
                .border_color(rgb(BORDER_FIELD))
                .text_color(rgb(TEXT_DIM)),
        })
        .child(format!("T{tier}"))
}

fn render_bounds(
    row: usize,
    ui: &FilterRowUi,
    min_hint: Option<String>,
    window: &Window,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .gap(px(1.))
        .child(render_bound_input(
            row,
            true,
            BoundBox {
                focus: &ui.min_focus,
                text: &ui.min_text,
                fresh: ui.min_fresh,
                hint: min_hint,
            },
            window,
            cx,
        ))
        .child(render_bound_input(
            row,
            false,
            BoundBox {
                focus: &ui.max_focus,
                text: &ui.max_text,
                fresh: ui.max_fresh,
                hint: None,
            },
            window,
            cx,
        ))
}

/// A min/max box's state: its focus, its text, whether the click that focused it selected that
/// text (`fresh`), and what it says on hover, if anything.
struct BoundBox<'a> {
    focus: &'a FocusHandle,
    text: &'a str,
    fresh: bool,
    hint: Option<String>,
}

/// One min/max box: shows `text` (or the min/max placeholder while empty), its edge warming
/// to gold under the pointer so it reads as editable, takes focus on click so
/// `PriceCheckApp::handle_filter_key` receives the keystrokes, and while focused keeps the gold
/// edge and shows a caret after the value -- highlighted as selected right after the click
/// (`fresh`), when typing replaces it. A press on it never toggles its row. A click never
/// activates the panel (see `app`'s overlay setup), so the box activates it: the keys must come
/// here, not to the game. A press anywhere else in the panel lets go of the keyboard, as any
/// field does; the panel losing it to the game does the same (`app::PriceCheckRoot`).
fn render_bound_input(
    row: usize,
    is_min: bool,
    bound_box: BoundBox<'_>,
    window: &Window,
    cx: &Context<PriceCheckApp>,
) -> impl IntoElement {
    let BoundBox {
        focus: focus_handle,
        text,
        fresh,
        hint,
    } = bound_box;
    let focused = focus_handle.is_focused(window);
    let focus_for_click = focus_handle.clone();
    let focus_for_outside = focus_handle.clone();
    let (key, placeholder) = if is_min {
        ("min", tr!("min"))
    } else {
        ("max", tr!("max"))
    };

    let element = div()
        .id(key)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(rems_from_px(BOUND_INPUT_WIDTH))
        .h(rems_from_px(BOUND_INPUT_HEIGHT))
        .bg(rgb(BG_FIELD))
        .border_1()
        .map(|this| {
            if is_min {
                this.rounded_l(rems_from_px(4.))
            } else {
                this.rounded_r(rems_from_px(4.))
            }
        })
        .text_size(rems_from_px(13.))
        .cursor_text()
        .track_focus(focus_handle)
        .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _window, cx| {
            view.handle_filter_key(row, is_min, event, cx);
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, _event: &MouseDownEvent, window, cx| {
                // Only the box: the row's own press toggles the filter.
                cx.stop_propagation();
                if let Ok(overlay) = Win32Overlay::from_window(window) {
                    cx.spawn(async move |_, _| overlay.activate()).detach();
                }
                focus_for_click.focus(window, cx);
                view.begin_bound_edit(row, is_min, cx);
            }),
        )
        .on_mouse_down_out(
            cx.listener(move |view, _event: &MouseDownEvent, window, cx| {
                if focus_for_outside.is_focused(window) {
                    window.blur(cx);
                    view.end_bound_edit(cx);
                }
            }),
        )
        .map(|this| {
            if text.is_empty() && !focused {
                this.text_size(rems_from_px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child(placeholder)
            } else {
                this.text_color(rgb(TEXT))
                    .child(
                        div()
                            .px(rems_from_px(1.))
                            .when(fresh && !text.is_empty(), |this| this.bg(alpha(GOLD, 0.3)))
                            .child(text.to_owned()),
                    )
                    .when(focused, |this| {
                        this.child(div().w(px(1.)).h(rems_from_px(14.)).bg(rgb(GOLD)))
                    })
            }
        })
        .when_some(hint, |this, hint| this.tooltip(hints::hint(hint)));
    ease_hover(key, element, move |element, hover| {
        let lit = if focused { 1. } else { 0.7 * hover };
        element
            .border_color(rgb(blend(BORDER_FIELD, GOLD, lit)))
            .shadow(glow(GOLD, if focused { 0.5 } else { 0.4 * hover }))
    })
}
