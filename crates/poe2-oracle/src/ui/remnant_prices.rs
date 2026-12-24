//! Prices beside the rows of the game's Runeshape Combinations book, while a remnant of an
//! Expedition -- or the player -- has it open: a plate at each row's right end, saying what the
//! row's reward sells for (`rune_prices`).
//!
//! The app's screen watcher (`screen_watch`) reads the book and says which rows it shows, at each
//! change, a scroll included; the plates follow it. Nothing here runs while the book is closed:
//! the plates' one window is opened with the first of them, goes down to a pixel each time the
//! book closes (`overlay_layout::PanelWindow`), and lets every click through to the game.
//!
//! The window covers a strip right of the list of rows, as tall as it, and shows the plates
//! alone (`Win32Overlay::set_region`), which so slide along with the rows without the window
//! being moved or sized.

use std::collections::{HashMap, HashSet};

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, Font, FontWeight, IntoElement, Pixels, Render,
    SharedString, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, div, font, point, prelude::*, px, rgb, size,
};

use crate::overlay_layout::{Cover, PanelResize, PanelWindow, PhysicalRect};
use crate::platform::client_log::{self, ClientLog};
use crate::platform::gpu_memory;
use crate::platform::lip_watch::{LipReport, OpenBook};
use crate::platform::win32::Win32Overlay;
use crate::price_check::{self, PriceCheckApp};
use crate::rune_book::{self, BookPlace};
use crate::rune_prices::{self, PlateWords};
use crate::screen_watch::{Looks, ScreenWatch};
use crate::tr;
use crate::ui::panel::format::currency_img;
use crate::ui::theme::{
    BASE_REM_SIZE, BG_BUTTON_HOVER, BG_PANEL, BORDER_GOLD, GOLD, TEXT, TEXT_DIM, TIER_TOP,
    rems_from_px,
};
use crate::xp_tracker::entered_area_level;

// The plates' lengths are in a 1080-row game's pixels, which the window's rem size turns into the
// game's own at its height, as the XP overlay's are.
/// A plate's height: under a row's.
const HEIGHT: f32 = 30.;
/// How far right of the rows' list the plates start.
const GAP: f32 = 2.;
/// The room inside a plate: at its ends, and between its parts.
const PADDING: f32 = 6.;
const PART_GAP: f32 = 5.;
const BORDER: f32 = 1.;
const ICON: f32 = 21.;
const PRICE_SIZE: f32 = 17.;
const NOTE_SIZE: f32 = 9.5;
/// The least size of a note in physical pixels: small print has to stay legible in a small game.
const NOTE_LEAST: f32 = 11.;
/// The window grows by this many physical pixels at a time, so that a wider price among the next
/// rows mostly finds room.
const WIDTH_STEP: i32 = 64;
const FACE: &str = "Segoe UI";

/// How the window's paints go through while it's up (`Win32Overlay::gate_paints_for`): for a
/// while after each change, and twice a second otherwise, for a currency's icon that came in.
const PAINT_BURST: std::time::Duration = std::time::Duration::from_millis(400);
const SAFETY_NET: std::time::Duration = std::time::Duration::from_millis(500);

/// What the plates are made of.
pub struct RemnantPrices {
    app: WeakEntity<PriceCheckApp>,
    screen: Entity<ScreenWatch>,
    /// `None` until first told, with nothing wanted of the watcher till then.
    cover: Option<Cover>,
    /// The book as last read, while it's open.
    book: Option<OpenBook>,
    /// The level of the area the character is in, for the rows that go by it.
    area_level: Asked<Option<u32>>,
    /// Whether the market was asked for since the book opened, and whether it came.
    market: Asked<bool>,
    plates: Vec<Plate>,
    /// Where the plates' window goes, once there are any.
    strip: PhysicalRect,
    window: PlatesWindow,
    /// How wide each letter is in the plates' face, bold or not, at a size of one pixel.
    advances: HashMap<(char, bool), f32>,
    /// The rows no combination fits that were logged, each once.
    logged: HashSet<String>,
}

/// Something asked for once while the book is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked<T> {
    No,
    Waiting,
    Answered(T),
}

/// The plates' platform window, and what was last applied to it.
struct PlatesWindow {
    /// An open is under way or done.
    opened: bool,
    /// Resolved on the window's first render, when the platform window exists.
    overlay: Option<Win32Overlay>,
    size: PanelWindow,
    region: Vec<PhysicalRect>,
    shown: bool,
}

/// One row's plate.
struct Plate {
    /// On screen, in physical pixels.
    rect: PhysicalRect,
    /// The amount, its currency's icon, and the currency's name for when there is no icon.
    price: Option<(SharedString, Option<SharedString>, SharedString)>,
    note: Option<SharedString>,
    best: bool,
}

/// The plates, unopened: the caller says what covers them ([`RemnantPrices::set_cover`]), which
/// starts the watching.
pub fn open(
    app: WeakEntity<PriceCheckApp>,
    screen: Entity<ScreenWatch>,
    cx: &mut App,
) -> Entity<RemnantPrices> {
    cx.new(|cx| {
        cx.subscribe(
            &screen,
            |prices: &mut RemnantPrices, _, Looks(looks), cx| {
                // Only the latest look at the book counts.
                let book = looks.iter().rev().find_map(|look| match look {
                    LipReport::Book(book) => Some(book.as_ref()),
                    LipReport::Idle | LipReport::Seen(_) => None,
                });
                if let Some(book) = book {
                    prices.on_book(book.cloned(), cx);
                }
            },
        )
        .detach();
        RemnantPrices {
            app,
            screen,
            cover: None,
            book: None,
            area_level: Asked::No,
            market: Asked::No,
            plates: Vec::new(),
            strip: PhysicalRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            window: PlatesWindow {
                opened: false,
                overlay: None,
                size: PanelWindow::Opened,
                region: Vec::new(),
                shown: false,
            },
            advances: HashMap::new(),
            logged: HashSet::new(),
        }
    })
}

impl RemnantPrices {
    /// Takes what keeps the plates off the screen now; pass it whenever it changes. The book is
    /// looked for only while the setting is on.
    pub fn set_cover(&mut self, cover: Cover, cx: &mut Context<Self>) {
        if self.cover.is_none_or(|last| last.off != cover.off) {
            self.screen.read(cx).watch_book(!cover.off);
        }
        self.cover = Some(cover);
        self.sync(cx);
    }

    /// Takes the book as it's open now, or that it closed.
    fn on_book(&mut self, book: Option<OpenBook>, cx: &mut Context<Self>) {
        match &book {
            Some(open) => {
                if self.book.is_none() {
                    log::info!(
                        "remnant prices: the book is open, {} rows",
                        open.rows.rows.len()
                    );
                }
                for runes in &open.rows.unknown {
                    if self.logged.insert(runes.clone()) {
                        log::info!("remnant prices: no combination fits the row {runes}");
                    }
                }
            }
            None => {
                self.area_level = Asked::No;
                self.market = Asked::No;
            }
        }
        self.book = book;
        if self.book.is_some() {
            self.ask_market(cx);
            self.ask_area_level(cx);
        }
        self.lay_out(cx);
    }

    /// Asks for the league's exchange market, once while the book is open: the one at hand prices
    /// the rows meanwhile, however old.
    fn ask_market(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.app.upgrade().filter(|_| self.market == Asked::No) else {
            return;
        };
        self.market = Asked::Waiting;
        cx.spawn(async move |this, cx| {
            let loaded = price_check::load_market(&app, cx)
                .await
                .inspect_err(|err| log::warn!("remnant prices: {err:#}"))
                .is_ok();
            this.update(cx, |prices, cx| {
                // The book may have closed meanwhile, and opened again.
                if prices.market == Asked::Waiting {
                    prices.market = Asked::Answered(loaded);
                    prices.lay_out(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Reads the area's level off the game's log, once while the book is open, if one of its
    /// rows goes by it.
    fn ask_area_level(&mut self, cx: &mut Context<Self>) {
        let goes_by_level = |book: &OpenBook| {
            book.rows.rows.iter().any(|row| {
                rune_book::book()
                    .combination(row.combination)
                    .is_some_and(|combination| combination.goes_by_level())
            })
        };
        if self.area_level != Asked::No || !self.book.as_ref().is_some_and(goes_by_level) {
            return;
        }
        self.area_level = Asked::Waiting;
        cx.spawn(async move |this, cx| {
            let level = cx
                .background_executor()
                .spawn(async {
                    let (_, levels) =
                        ClientLog::open(client_log::HISTORY_BYTES, entered_area_level)?;
                    levels.last().copied()
                })
                .await;
            this.update(cx, |prices, cx| {
                if prices.area_level == Asked::Waiting {
                    prices.area_level = Asked::Answered(level);
                    prices.lay_out(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Makes the plates of the rows the book shows, at the prices at hand.
    fn lay_out(&mut self, cx: &mut Context<Self>) {
        self.plates.clear();
        if let Some(book) = self.book.take() {
            let words = self.words(&book, cx);
            self.place(&book.place, words, cx);
            self.book = Some(book);
        } else {
            self.strip.width = 0;
        }
        cx.notify();
        if let Some(overlay) = self.window.overlay {
            overlay.repaint();
        }
        self.sync(cx);
    }

    /// What each row's plate says, and the middle of the line it goes beside: nothing while the
    /// first market of the run is on its way, and one word of it if it never came.
    fn words(&self, book: &OpenBook, cx: &App) -> Vec<(i32, PlateWords)> {
        let app = self.app.upgrade();
        let market = app.as_ref().and_then(|app| app.read(cx).market());
        let list = book.place.list();
        // The name of a tall row at the list's end may be scrolled past it.
        let rows = book
            .rows
            .rows
            .iter()
            .filter(|row| list.contains(&row.middle));
        let Some(market) = market else {
            let failed = self.market == Asked::Answered(false);
            return rows
                .take(usize::from(failed))
                .map(|row| {
                    let words = PlateWords {
                        price: None,
                        note: Some(tr!("the prices didn't load").to_owned()),
                        best: false,
                    };
                    (row.middle, words)
                })
                .collect();
        };
        let area_level = match self.area_level {
            Asked::Answered(level) => level,
            Asked::No | Asked::Waiting => None,
        };
        rune_prices::price_rows(rows, rune_book::book(), area_level, |item| {
            rune_prices::sold(market, item)
        })
        .iter()
        .map(|row| (row.middle, rune_prices::plate_words(row, market)))
        .collect()
    }

    /// Puts plates saying `words` in the strip right of the rows, each about its row's middle.
    fn place(&mut self, place: &BookPlace, words: Vec<(i32, PlateWords)>, cx: &App) {
        let unit = place.hud_pixel();
        let physical = |length: f32| (length * unit).round() as i32;
        let left = place.list_right() + physical(GAP);
        let app = self.app.upgrade();
        for (middle, words) in words {
            let price = words.price.map(|(amount, currency)| {
                let state = app.as_ref().map(|app| app.read(cx));
                let id = currency.trade_id();
                let icon = state.and_then(|state| state.currency_icon(id));
                let name = state.and_then(|state| state.currency_name(id));
                (
                    SharedString::from(amount),
                    icon.map(|icon| SharedString::from(icon.to_owned())),
                    SharedString::from(name.unwrap_or(id).to_owned()),
                )
            });
            let note = words.note.map(SharedString::from);
            let mut parts = 0;
            let mut width = 0.;
            if let Some((amount, icon, name)) = &price {
                parts += 2;
                width += self.laid_width(amount, PRICE_SIZE * unit, true, cx);
                width += match icon {
                    Some(_) => ICON * unit,
                    None => self.laid_width(name, NOTE_SIZE * unit, false, cx),
                };
            }
            if let Some(note) = &note {
                parts += 1;
                width += self.laid_width(note, note_size(unit), false, cx);
            }
            width += (2. * (PADDING + BORDER) + PART_GAP * (parts - 1).max(0) as f32) * unit;
            let height = physical(HEIGHT);
            self.plates.push(Plate {
                rect: PhysicalRect {
                    x: left,
                    y: middle - height / 2,
                    // A pixel spare: the parts are laid out in fractions of one.
                    width: width.ceil() as i32 + 1,
                    height,
                },
                price,
                note,
                best: words.best,
            });
        }
        let widest = self.plates.iter().map(|plate| plate.rect.width).max();
        let list = place.list();
        let half = physical(HEIGHT) / 2 + 1;
        self.strip = PhysicalRect {
            x: left,
            y: list.start - half,
            // No narrower again till the book closes.
            width: widest
                .map_or(0, |width| {
                    (width + WIDTH_STEP - 1) / WIDTH_STEP * WIDTH_STEP
                })
                .max(self.strip.width),
            height: list.end - list.start + 2 * half,
        };
    }

    /// How wide `text` is laid out in the plates' face `size` pixels tall.
    fn laid_width(&mut self, text: &str, size: f32, bold: bool, cx: &App) -> f32 {
        /// Large enough for a letter's hinting not to tell.
        const MEASURED_AT: f32 = 100.;
        let text_system = cx.text_system();
        text.chars()
            .map(|letter| {
                *self.advances.entry((letter, bold)).or_insert_with(|| {
                    let font = text_system.resolve_font(&face(bold));
                    let width = text_system.layout_width(font, px(MEASURED_AT), letter);
                    f32::from(width) / MEASURED_AT
                })
            })
            .sum::<f32>()
            * size
    }

    /// Brings the window in line with the plates and what covers them. Called at each change, not
    /// from `render` alone: a hidden GPUI window is never redrawn.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let strip = self.strip;
        let region: Vec<PhysicalRect> = self
            .plates
            .iter()
            .filter(|plate| self.cover.is_some_and(|cover| cover.clears(&plate.rect)))
            .map(|plate| PhysicalRect {
                x: plate.rect.x - strip.x,
                y: plate.rect.y - strip.y,
                ..plate.rect
            })
            .collect();
        let shows = !region.is_empty();
        let Some(overlay) = self.window.overlay else {
            if shows && !self.window.opened {
                self.window.opened = true;
                self.open_window(cx);
            }
            return;
        };
        let (size, resize) = self.window.size.next(shows, shows.then_some(strip));
        self.window.size = size;
        let region = (shows && region != self.window.region).then_some(region);
        if let Some(region) = &region {
            self.window.region.clone_from(region);
        }
        let shown = (shows != self.window.shown).then_some(shows);
        self.window.shown = shows;
        if resize.is_none() && region.is_none() && shown.is_none() {
            return;
        }
        // Deferred, in this order: these send the window messages, which GPUI's own window state
        // takes, and the window never shows unplaced or unshaped.
        cx.spawn(async move |this, cx| {
            let warn = |err: anyhow::Error| log::warn!("{err:#}");
            if shown == Some(false) {
                overlay.set_shown(false);
            }
            if let Some(region) = &region {
                let _ = overlay
                    .set_region(region)
                    .inspect_err(|err| log::warn!("{err:#}"));
            }
            match resize {
                Some(PanelResize::Place(rect)) => {
                    let _ = overlay.set_bounds(rect).map_err(warn);
                }
                Some(PanelResize::Shrink) => {
                    let _ = overlay.shrink().map_err(warn);
                }
                None => {}
            }
            if shown == Some(true) {
                overlay.set_shown(true);
            }
            if resize != Some(PanelResize::Shrink) {
                return;
            }
            // What the shrink let go of is freed once the GPU is done with it, unless the book is
            // open again by then.
            cx.background_executor()
                .timer(gpu_memory::RELEASE_AFTER)
                .await;
            let hidden = this
                .read_with(cx, |prices, _| !prices.window.shown)
                .unwrap_or(false);
            if hidden {
                gpu_memory::release("remnant prices hidden");
            }
        })
        .detach();
    }

    /// Opens the plates' window, hidden, from a task of its own: opening it draws it, which reads
    /// this.
    fn open_window(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let Some(prices) = this.upgrade() else {
                return;
            };
            let opened = cx.update(|cx| {
                cx.open_window(window_options(), |window, cx| {
                    window.set_window_title("PoE2 Oracle — Remnants");
                    cx.new(|cx| {
                        cx.observe(&prices, |_, _, cx| cx.notify()).detach();
                        Plates { prices }
                    })
                })
            });
            if let Err(err) = opened {
                log::warn!("remnant prices: the plates' window didn't open: {err:#}");
            }
        })
        .detach();
    }

    /// Takes the plates' platform window once it exists: frameless, opaque to Windows -- the
    /// plates cover all it shows -- and letting clicks through to the game.
    fn attach(&mut self, overlay: Win32Overlay, cx: &mut Context<Self>) {
        if let Err(err) = overlay.disable_dwm_frame() {
            log::warn!("{err:#}");
        }
        // Spawned before the sync's first task, so the window is ready by the time it's shown.
        cx.spawn(async move |_, _| {
            for done in [
                overlay.clear_backdrop(),
                overlay.remove_frame(),
                overlay.set_click_through(true),
                overlay.gate_paints_for(PAINT_BURST, SAFETY_NET),
            ] {
                if let Err(err) = done {
                    log::warn!("{err:#}");
                }
            }
        })
        .detach();
        self.window.overlay = Some(overlay);
        self.sync(cx);
    }
}

fn window_options() -> WindowOptions {
    WindowOptions {
        // Placeholder: the first sync puts the window beside the book, then shows it.
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size(px(1.), px(1.)),
        ))),
        titlebar: None,
        // For GPUI only, whose words are then grayscale, as on the XP overlay's plates.
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::PopUp,
        is_movable: false,
        focus: false,
        show: false,
        ..Default::default()
    }
}

fn face(bold: bool) -> Font {
    Font {
        weight: if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        ..font(FACE)
    }
}

/// A note's size in physical pixels, `unit` of them to one of a 1080-row game.
fn note_size(unit: f32) -> f32 {
    (NOTE_SIZE * unit).max(NOTE_LEAST)
}

/// The window's root view: it draws what [`RemnantPrices`] laid out.
struct Plates {
    prices: Entity<RemnantPrices>,
}

impl Render for Plates {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.prices.read(cx).window.overlay.is_none() {
            match Win32Overlay::from_window(window) {
                Ok(overlay) => self
                    .prices
                    .update(cx, |prices, cx| prices.attach(overlay, cx)),
                Err(err) => log::warn!("Win32Overlay::from_window failed: {err:?}"),
            }
        }
        let prices = self.prices.read(cx);
        let scale = window.scale_factor();
        let Some(book) = &prices.book else {
            return div();
        };
        let unit = book.place.hud_pixel();
        window.set_rem_size(px(BASE_REM_SIZE * unit / scale));
        let strip = prices.strip;
        let logical = |length: i32| px(length as f32 / scale);
        let note_size = px(note_size(unit) / scale);
        div()
            .size_full()
            .children(prices.plates.iter().map(|plate| {
                let rect = plate.rect;
                draw_plate(plate, note_size)
                    .absolute()
                    .left(logical(rect.x - strip.x))
                    .top(logical(rect.y - strip.y))
                    .w(logical(rect.width))
                    .h(logical(rect.height))
            }))
    }
}

fn draw_plate(plate: &Plate, note_size: Pixels) -> gpui::Div {
    let (ground, border, price, note) = if plate.best {
        (BG_BUTTON_HOVER, GOLD, TIER_TOP, GOLD)
    } else {
        (BG_PANEL, BORDER_GOLD, TEXT, TEXT_DIM)
    };
    let small = |words: &SharedString| {
        div()
            .text_size(note_size)
            .text_color(rgb(note))
            .child(words.clone())
    };
    div()
        .flex()
        .items_center()
        .gap(rems_from_px(PART_GAP))
        .px(rems_from_px(PADDING))
        .border(rems_from_px(BORDER))
        .border_color(rgb(border))
        .bg(rgb(ground))
        .font_family(FACE)
        .whitespace_nowrap()
        .overflow_hidden()
        .children(plate.price.as_ref().map(|(amount, icon, name)| {
            let currency = match currency_img(icon.as_deref(), ICON) {
                Some(icon) => icon.into_any_element(),
                None => small(name).into_any_element(),
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(rems_from_px(PART_GAP))
                .child(currency)
                .child(
                    div()
                        .text_size(rems_from_px(PRICE_SIZE))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(price))
                        .child(amount.clone()),
                )
        }))
        .children(plate.note.as_ref().map(small))
}
