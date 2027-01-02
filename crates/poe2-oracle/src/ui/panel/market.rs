//! A Currency Exchange item's market card, priced by GGG's record of the exchange rather than
//! from listings: a card a step above the panel, hairlines between its parts.

use gpui::{
    FontWeight, IntoElement, PathBuilder, canvas, div, linear_color_stop, linear_gradient, point,
    prelude::*, rgb,
};

use oracle_protocol::UsageCount;
use poe2_domain::ParsedItem;
use trade_client::cx::{Market, MarketPrice, TradedHours};
use trade_client::rates::PriceUnit;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use crate::i18n;
use crate::price_check::PriceCheckApp;
use crate::tr;
use crate::ui::style::CARD_RADIUS;
use crate::ui::theme::{
    BG_CARD, BORDER_CARD, BORDER_ROW, CONTENT_PADDING, PRICE_FALL, PRICE_RISE, TEXT_DIM,
    TEXT_MUTED, TEXT_WARNING, rems_from_px,
};

use super::format::{amount_in, currency_img};
use super::results::render_link;

/// A Currency Exchange item's market: the value in the unit that reads best with its icon, the
/// other units, how many a divine buys when it's cheap, its last week of prices and the change,
/// the hourly volume, the most traded pair, what the copied stack is worth, and the hours the
/// value comes from. In a private league, whose public league's market it is, first.
pub(super) fn render_market_card(
    state: &PriceCheckApp,
    item: &ParsedItem,
    market: &Market,
    price: &MarketPrice,
) -> impl IntoElement {
    let divines = price.divine_value;
    let (value, unit) = value_not_in_itself(market, price, divines);
    // The other core currencies it's worth, each with its icon: "= 0,77 [ex] · 1,2 [chaos]".
    let mut equivalents = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(rems_from_px(4.))
        .text_xs()
        .text_color(rgb(TEXT_DIM))
        .child("=");
    for (index, (amount, id)) in [
        (divines, PriceUnit::Divine.trade_id()),
        (
            divines * market.exalted_per_divine,
            PriceUnit::Exalted.trade_id(),
        ),
        (divines * market.chaos_per_divine, "chaos"),
    ]
    .into_iter()
    .filter(|&(_, id)| id != unit.trade_id() && id != price.id)
    .enumerate()
    {
        if index > 0 {
            equivalents = equivalents.child("·");
        }
        equivalents = equivalents.child(amount_in(state, i18n::number(amount), id, 14.));
    }
    let change_color = match price.change_7d {
        Some(change) if change < 0.0 => PRICE_FALL,
        _ => PRICE_RISE,
    };
    let stack = item
        .stack_size
        .map(|(count, _)| count)
        .filter(|&count| count > 1);

    div()
        .flex()
        .flex_col()
        .mt(rems_from_px(12.))
        .rounded(rems_from_px(CARD_RADIUS))
        .border_1()
        .border_color(rgb(BORDER_CARD))
        .bg(rgb(BG_CARD))
        .child(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(12.))
                .p(rems_from_px(CONTENT_PADDING))
                .children(currency_img(state.currency_icon(&price.id), 44.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(rems_from_px(2.))
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(rems_from_px(6.))
                                .text_size(rems_from_px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("≈ {}", i18n::number(value)))
                                .children(currency_img(state.currency_icon(unit.trade_id()), 24.)),
                        )
                        .child(equivalents)
                        .when(divines < 1.0, |this| {
                            this.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(rems_from_px(4.))
                                    .text_xs()
                                    .text_color(rgb(TEXT_DIM))
                                    .child(amount_in(state, "1".to_owned(), "divine", 14.))
                                    .child("=")
                                    .child(amount_in(
                                        state,
                                        i18n::compact(1.0 / divines),
                                        &price.id,
                                        14.,
                                    )),
                            )
                        }),
                ),
        )
        .children(state.reference_league_name().map(|league| {
            div()
                .px(rems_from_px(CONTENT_PADDING))
                .py(rems_from_px(6.))
                .border_t_1()
                .border_color(rgb(BORDER_ROW))
                .text_xs()
                .text_color(rgb(TEXT_WARNING))
                .child(tr!(
                    "Prices from {league}: a private league trades too little on the exchange.",
                    league = league
                ))
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(4.))
                .px(rems_from_px(CONTENT_PADDING))
                .py(rems_from_px(8.))
                .border_t_1()
                .border_color(rgb(BORDER_ROW))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_xs()
                        .child(div().text_color(rgb(TEXT_DIM)).child(tr!("Last 7 days")))
                        .child(
                            div()
                                .text_color(rgb(change_color))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(match price.change_7d {
                                    Some(change) => i18n::percent(format!("{change:+.0}")),
                                    None if state.week_loading() => "…".to_owned(),
                                    None => tr!("not enough data").to_owned(),
                                }),
                        ),
                )
                .child(render_sparkline(&price.sparkline, change_color)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(rems_from_px(4.))
                .px(rems_from_px(CONTENT_PADDING))
                .py(rems_from_px(8.))
                .border_t_1()
                .border_color(rgb(BORDER_ROW))
                .text_xs()
                .child(market_line(
                    tr!("Volume per hour"),
                    div()
                        .flex()
                        .items_center()
                        .gap(rems_from_px(3.))
                        .child(i18n::compact(price.volume_divine))
                        .children(currency_img(state.currency_icon("divine"), 14.)),
                ))
                .child(market_line(
                    tr!("Most traded pair"),
                    most_traded_pair(state, price),
                ))
                .children(stack.map(|count| {
                    let (total, total_unit) =
                        value_not_in_itself(market, price, divines * f64::from(count));
                    market_line(
                        tr!("Your stack"),
                        div()
                            .flex()
                            .items_center()
                            .gap(rems_from_px(4.))
                            .child(tr!("×{count} ≈", count = count))
                            .child(amount_in(
                                state,
                                i18n::number(total),
                                total_unit.trade_id(),
                                14.,
                            )),
                    )
                })),
        )
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .px(rems_from_px(CONTENT_PADDING))
                .py(rems_from_px(6.))
                .border_t_1()
                .border_color(rgb(BORDER_ROW))
                .text_xs()
                .text_color(rgb(TEXT_MUTED))
                .child(tr!(
                    "{category} · rate for {hours}",
                    category = category_name(&price.category),
                    hours = local_hours(price.hours)
                ))
                .children(
                    price
                        .details_url
                        .clone()
                        .map(|url| render_link("poe2scout ↗", url, UsageCount::LinkPoe2scout)),
                ),
        )
}

/// `divines` in the unit that reads best for it -- except the item's own unit: a core currency is
/// never priced in itself, so a Divine Orb reads in exalted and an Exalted Orb in divines.
fn value_not_in_itself(market: &Market, price: &MarketPrice, divines: f64) -> (f64, PriceUnit) {
    match market.in_display_unit(divines) {
        (_, PriceUnit::Divine) if price.id == PriceUnit::Divine.trade_id() => {
            (divines * market.exalted_per_divine, PriceUnit::Exalted)
        }
        (_, PriceUnit::Exalted) if price.id == PriceUnit::Exalted.trade_id() => {
            (divines, PriceUnit::Divine)
        }
        shown => shown,
    }
}

fn market_line(label: &'static str, value: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .items_center()
        .child(div().text_color(rgb(TEXT_DIM)).child(label))
        .child(value)
}

/// The item's busiest pair with a core currency and its rate, written the way that reads best --
/// "1 [div] ⇆ 164 [item]" for a cheap item, "4,1k [div] ⇆ 1 [item]" for a dear one. The rate
/// always means units of the item per unit of that currency.
fn most_traded_pair(state: &PriceCheckApp, price: &MarketPrice) -> impl IntoElement {
    let rate = price.most_traded_rate;
    let (currency_amount, item_amount) = if rate >= 1.0 {
        (1.0, rate)
    } else {
        (1.0 / rate, 1.0)
    };
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(3.))
        .child(i18n::compact(currency_amount))
        .children(currency_img(
            state.currency_icon(&price.most_traded_with),
            14.,
        ))
        .child(format!("⇆ {}", i18n::compact(item_amount)))
        .children(currency_img(state.currency_icon(&price.id), 14.))
}

/// The trade site's group of exchange items `category` (its id there), named as the site in the
/// interface language names it.
fn category_name(category: &str) -> &str {
    match category {
        "Currency" => tr!("Currency"),
        "Fragments" => tr!("Fragments"),
        // The Russian site leaves this one in English; the Russian words are the game's.
        "Forgemarks" => tr!("Forgemarks & Bloodmarks"),
        "Verisium" => tr!("Verisium"),
        "Runes" => tr!("Runes"),
        "Expedition" => tr!("Expedition"),
        "Vaal" => tr!("Vaal"),
        "Delirium" => tr!("Delirium"),
        "Breach" => tr!("Breach"),
        "Ritual" => tr!("Ritual"),
        "Abyss" => tr!("Abyssal Bones"),
        "Essences" => tr!("Essences"),
        "UncutGems" => tr!("Uncut Gems"),
        "LineageSupportGems" => tr!("Lineage Support Gems"),
        "Waystones" => tr!("Waystones"),
        other => other,
    }
}

/// The hours a price comes from on the player's clock: `09:00–10:00`, dated when not today's:
/// `22.09 09:00–10:00`, `Sep 22 09:00–10:00`.
fn local_hours(hours: TradedHours) -> String {
    let (start, end) = (local_time(hours.start), local_time(hours.end));
    let today = unsafe { GetLocalTime() };
    let date = if (start.wYear, start.wMonth, start.wDay) == (today.wYear, today.wMonth, today.wDay)
    {
        String::new()
    } else {
        format!("{} ", i18n::day_month(start.wDay, start.wMonth))
    };
    format!(
        "{date}{:02}:{:02}–{:02}:{:02}",
        start.wHour, start.wMinute, end.wHour, end.wMinute
    )
}

/// A unix time on the player's clock, by the time zone rules of that date.
fn local_time(unix: u64) -> SYSTEMTIME {
    // FILETIME counts 100 ns ticks since 1601-01-01 UTC.
    let ticks = (unix + 11_644_473_600) * 10_000_000;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // Neither fails for an hour of GGG's record; should the zone rules, UTC it is.
    unsafe {
        let _ = FileTimeToSystemTime(&file_time, &mut utc);
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_err() {
            local = utc;
        }
    }
    local
}

/// The item's week: the day-by-day change (percent against its first day) as a line over a
/// fading area, in the colour of the week's change -- points evenly spaced by day, the line broken
/// where a day had no price, and a y axis that always spans at least -5..+5 % so a flat week reads
/// flat.
fn render_sparkline(points: &[Option<f64>], color: u32) -> impl IntoElement {
    let count = points.len();
    let points = points.to_vec();
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let (low, high) = points
                .iter()
                .flatten()
                .fold((-5.0_f64, 5.0_f64), |(low, high), &value| {
                    (low.min(value), high.max(value))
                });
            // Painted in pixels, scaled with the rest of the panel.
            let rem_size = window.rem_size();
            let inset = rems_from_px(2.).to_pixels(rem_size);
            let width = bounds.size.width - inset * 2.;
            let height = bounds.size.height - inset * 2.;
            let at = |index: usize, value: f64| {
                point(
                    bounds.left()
                        + inset
                        + width * (index as f32 / count.saturating_sub(1).max(1) as f32),
                    bounds.top() + inset + height * ((high - value) / (high - low)) as f32,
                )
            };

            // Each run of consecutive trading days is its own line.
            let runs = points
                .iter()
                .enumerate()
                .collect::<Vec<_>>()
                .split(|(_, value)| value.is_none())
                .map(|run| {
                    run.iter()
                        .filter_map(|&(index, value)| value.map(|value| at(index, value)))
                        .collect::<Vec<_>>()
                })
                .filter(|run| run.len() >= 2)
                .collect::<Vec<_>>();
            for run in &runs {
                let (first, last) = (run[0], run[run.len() - 1]);
                let mut area = PathBuilder::fill();
                area.move_to(point(first.x, bounds.bottom()));
                for &vertex in run {
                    area.line_to(vertex);
                }
                area.line_to(point(last.x, bounds.bottom()));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(
                        path,
                        linear_gradient(
                            180.,
                            linear_color_stop(rgb(color).alpha(0.35), 0.),
                            linear_color_stop(rgb(color).alpha(0.), 1.),
                        ),
                    );
                }
                let mut line = PathBuilder::stroke(rems_from_px(1.5).to_pixels(rem_size));
                line.move_to(first);
                for &vertex in &run[1..] {
                    line.line_to(vertex);
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, rgb(color));
                }
            }
        },
    )
    .w_full()
    .h(rems_from_px(48.))
}
