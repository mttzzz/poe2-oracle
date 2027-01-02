//! Prices beside the rows of the game's Runeshape Combinations book, while a remnant of an
//! Expedition -- or the player -- has it open: a plate in the page's left margin, before each
//! row's runes, saying what the row's reward sells for (`rune_prices`). On the right the game puts
//! the tooltip of the row under the pointer.
//!
//! The app's screen watcher (`screen_watch`) reads the book and says which rows it shows, at each
//! change, a scroll included; the plates follow it. Nothing here runs while the book is closed:
//! the plates' one window is opened with the first of them, goes down to a pixel each time the
//! book closes (`overlay_layout::PanelWindow`), and lets every click through to the game.
//!
//! The window covers a strip of the margin as tall as the list of rows, and shows the plates alone
//! (`Win32Overlay::set_region`), which so slide along with the rows without the window being moved
//! or sized. The watcher sees the plates too, being on the screen: they stay left of all it reads
//! (`rune_book`).

use std::collections::{HashMap, HashSet};

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, Font, FontWeight, IntoElement, Render,
    SharedString, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, div, font, point, prelude::*, px, rgb, size,
};
use oracle_protocol::GemPrice;

use crate::overlay_layout::{Cover, PanelResize, PanelWindow, PhysicalRect};
use crate::platform::client_log::{self, ClientLog};
use crate::platform::gpu_memory;
use crate::platform::lip_watch::{LipReport, OpenBook};
use crate::platform::win32::Win32Overlay;
use crate::price_check::{self, PriceCheckApp};
use crate::rune_book::{self, BookPlace, BookRow, Seen};
use crate::rune_prices::{self, PlateWords, Tone};
use crate::screen_watch::{Looks, ScreenWatch};
use crate::ui::panel::format::currency_img;
use crate::ui::theme::{
    BASE_REM_SIZE, BG_BUTTON_HOVER, BG_PANEL, BORDER_GOLD, GOLD, TEXT, TEXT_DIM, TIER_TOP,
    rems_from_px,
};
use crate::xp_tracker::entered_area_level;

// The plates' lengths are in a 1080-row game's pixels, which the window's rem size turns into the
// game's own at its height, as the XP overlay's are.
/// A plate's height, about a row's: there's one every 47.5. It's as wide as the margin.
const HEIGHT: f32 = 42.;
const BORDER: f32 = 1.;
/// The room at a price's ends.
const PADDING: f32 = 2.;
/// A price's size, unless it's too wide for the plate at it, and its line's height.
const PRICE_SIZE: f32 = 17.;
const PRICE_LINE: f32 = 18.;
/// The currency's icon, under the price.
const ICON: f32 = 17.;
/// A reward of several has its price and the icon side by side, this far apart and with this much
/// room at their ends, and under them what makes up the price, at most as large as this.
const STACK_ICON: f32 = 15.;
const STACK_GAP: f32 = 2.;
const STACK_PADDING: f32 = 4.;
const PIECES_SIZE: f32 = 11.;
const PIECES_LINE: f32 = 14.;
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
    /// The league the prices were asked for.
    league: String,
    /// The level of the area the character is in, for the rows that go by it.
    area_level: Asked<Option<u32>>,
    /// Whether the market was asked for since the book opened, and whether it came.
    market: Asked<bool>,
    /// What the skill gems are listed for, for the rows that give one.
    gems: Asked<Vec<GemPrice>>,
    plates: Vec<Plate>,
    /// Where the plates' window goes, once there are any.
    strip: PhysicalRect,
    window: PlatesWindow,
    /// How wide each letter is in the plates' face at a size of one pixel.
    advances: HashMap<char, f32>,
    /// The rows no combination fits that were logged, each once.
    logged: HashSet<String>,
}

/// Something asked for once while the book is open, and again for another league.
#[derive(Debug, Clone, Copy, PartialEq)]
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
    text: SharedString,
    /// The text's size, in a 1080-row game's pixels.
    size: f32,
    /// Of a reward of several, what makes up the price, and its size.
    pieces: Option<(SharedString, f32)>,
    /// The currency's icon.
    icon: Option<SharedString>,
    tone: Tone,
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
        if let Some(app) = app.upgrade() {
            cx.observe(&app, |prices: &mut RemnantPrices, app, cx| {
                // The player picked another league with the book open.
                if prices.book.is_some() && prices.league != app.read(cx).league() {
                    prices.ask(cx);
                    prices.lay_out(cx);
                }
            })
            .detach();
        }
        RemnantPrices {
            app,
            screen,
            cover: None,
            book: None,
            league: String::new(),
            area_level: Asked::No,
            market: Asked::No,
            gems: Asked::No,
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
                self.gems = Asked::No;
            }
        }
        self.book = book;
        if self.book.is_some() {
            self.ask(cx);
        }
        self.lay_out(cx);
    }

    /// Asks for what the open book's rows are priced by and hasn't been asked for since it opened,
    /// or since the league changed.
    fn ask(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let league = app.read(cx).league();
        if self.league != league {
            league.clone_into(&mut self.league);
            self.market = Asked::No;
            self.gems = Asked::No;
        }
        self.ask_market(&app, cx);
        self.ask_area_level(cx);
        self.ask_gems(&app, cx);
    }

    /// Asks for the league's exchange market: the one at hand prices the rows meanwhile, however
    /// old.
    fn ask_market(&mut self, app: &Entity<PriceCheckApp>, cx: &mut Context<Self>) {
        if self.market != Asked::No {
            return;
        }
        self.market = Asked::Waiting;
        let (app, league) = (app.clone(), self.league.clone());
        cx.spawn(async move |this, cx| {
            let loaded = price_check::load_market(&app, cx)
                .await
                .inspect_err(|err| log::warn!("remnant prices: {err:#}"))
                .is_ok();
            this.update(cx, |prices, cx| {
                // The book may have closed meanwhile, and opened again.
                if prices.market == Asked::Waiting && prices.league == league {
                    prices.market = Asked::Answered(loaded);
                    prices.lay_out(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Reads the area's level off the game's log, if one of the rows goes by it.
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

    /// Asks for the skill gems' prices, if one of the rows gives one.
    fn ask_gems(&mut self, app: &Entity<PriceCheckApp>, cx: &mut Context<Self>) {
        let gives_gem = |book: &OpenBook| book.rows.rows.iter().any(gives_gem);
        if self.gems != Asked::No || !self.book.as_ref().is_some_and(gives_gem) {
            return;
        }
        self.gems = Asked::Waiting;
        let (app, league) = (app.clone(), self.league.clone());
        cx.spawn(async move |this, cx| {
            let gems = price_check::load_gem_prices(&app, cx)
                .await
                .inspect_err(|err| log::warn!("remnant prices: {err:#}"))
                .unwrap_or_default();
            this.update(cx, |prices, cx| {
                if prices.gems == Asked::Waiting && prices.league == league {
                    prices.gems = Asked::Answered(gems);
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
        }
        cx.notify();
        if let Some(overlay) = self.window.overlay {
            overlay.repaint();
        }
        self.sync(cx);
    }

    /// What each row's plate says, and the middle of the runes it goes beside: nothing of a row
    /// whose price is still on its way, or that something covers.
    fn words(&self, book: &OpenBook, cx: &App) -> Vec<(i32, PlateWords)> {
        let app = self.app.upgrade();
        let rows = book.rows.rows.iter();
        let Some(market) = app.as_ref().and_then(|app| app.read(cx).market()) else {
            let failed = self.market == Asked::Answered(false);
            return rows
                .filter(|row| failed && row.seen != Seen::Nothing)
                .map(|row| (row.middle, PlateWords::unpriced()))
                .collect();
        };
        let area_level = match self.area_level {
            Asked::Answered(level) => level,
            Asked::No | Asked::Waiting => None,
        };
        let (gems, came) = match &self.gems {
            Asked::Answered(gems) => (gems.as_slice(), true),
            Asked::No | Asked::Waiting => (&[][..], false),
        };
        let rows = rows.filter(|row| came || !gives_gem(row));
        rune_prices::price_rows(rows, rune_book::book(), area_level, |reward| {
            rune_prices::sold(reward, market, gems)
        })
        .iter()
        .filter(|row| !row.covered)
        .map(|row| {
            let words = rune_prices::plate_words(row, |divines| market.in_display_unit(divines));
            (row.middle, words)
        })
        .collect()
    }

    /// Puts plates saying `words` in the page's margin, each about its row's middle.
    fn place(&mut self, place: &BookPlace, words: Vec<(i32, PlateWords)>, cx: &App) {
        let unit = place.hud_pixel();
        let margin = place.margin();
        let (left, width) = (margin.start, margin.end - margin.start);
        let height = (HEIGHT * unit).round() as i32;
        let app = self.app.upgrade();
        for (middle, words) in words {
            let icon = words.unit.and_then(|unit| {
                let icon = app.as_ref()?.read(cx).currency_icon(unit.trade_id())?;
                Some(SharedString::from(icon.to_owned()))
            });
            let room = |padding: f32| width as f32 / unit - 2. * (BORDER + padding);
            let laid = self.laid_width(&words.text, cx);
            let (size, pieces) = match words.pieces {
                None => (PRICE_SIZE.min(room(PADDING) / laid), None),
                // The price and the icon shrink together until both fit, and so does the line
                // under them on its own.
                Some(pieces) => {
                    let room = room(STACK_PADDING);
                    let line = PRICE_SIZE * laid + STACK_GAP + STACK_ICON;
                    let fit = PIECES_SIZE.min(room / self.laid_width(&pieces, cx));
                    let size = PRICE_SIZE * (room / line).min(1.);
                    (size, Some((pieces.into(), fit)))
                }
            };
            self.plates.push(Plate {
                rect: PhysicalRect {
                    x: left,
                    y: middle - height / 2,
                    width,
                    height,
                },
                text: words.text.into(),
                size,
                pieces,
                icon,
                tone: words.tone,
            });
        }
        // Plates reach past the list's ends by half their height at most.
        let list = place.list();
        self.strip = PhysicalRect {
            x: left,
            y: list.start - height,
            width,
            height: list.end - list.start + 2 * height,
        };
    }

    /// How wide `text` is laid out in the plates' face at a size of one pixel.
    fn laid_width(&mut self, text: &str, cx: &App) -> f32 {
        /// Large enough for a letter's hinting not to tell.
        const MEASURED_AT: f32 = 100.;
        let text_system = cx.text_system();
        text.chars()
            .map(|letter| {
                *self.advances.entry(letter).or_insert_with(|| {
                    let font = text_system.resolve_font(&face());
                    let width = text_system.layout_width(font, px(MEASURED_AT), letter);
                    f32::from(width) / MEASURED_AT
                })
            })
            .sum()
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

fn face() -> Font {
    Font {
        weight: FontWeight::BOLD,
        ..font(FACE)
    }
}

/// Whether `row` gives a skill gem.
fn gives_gem(row: &BookRow) -> bool {
    rune_book::book()
        .combination(row.combination)
        .is_some_and(|combination| {
            combination
                .rewards
                .iter()
                .any(|reward| reward.gem.is_some())
        })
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
        div()
            .size_full()
            .children(prices.plates.iter().map(|plate| {
                let rect = plate.rect;
                draw_plate(plate)
                    .absolute()
                    .left(logical(rect.x - strip.x))
                    .top(logical(rect.y - strip.y))
                    .w(logical(rect.width))
                    .h(logical(rect.height))
            }))
    }
}

fn draw_plate(plate: &Plate) -> gpui::Div {
    let (ground, border, price) = match plate.tone {
        Tone::Best => (BG_BUTTON_HOVER, GOLD, TIER_TOP),
        Tone::Plain => (BG_PANEL, BORDER_GOLD, TEXT),
        Tone::Faint => (BG_PANEL, BORDER_GOLD, TEXT_DIM),
    };
    let words = |text: &SharedString, size: f32, line: f32, color: u32| {
        div()
            .font(face())
            .text_size(rems_from_px(size))
            .line_height(rems_from_px(line))
            .text_color(rgb(color))
            .whitespace_nowrap()
            .child(text.clone())
    };
    let icon = |size| currency_img(plate.icon.as_deref(), size);
    let number = words(&plate.text, plate.size, PRICE_LINE, price);
    let plate_of = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .border(rems_from_px(BORDER))
        .border_color(rgb(border))
        .bg(rgb(ground))
        .overflow_hidden();
    match &plate.pieces {
        None => plate_of.child(number).children(icon(ICON)),
        Some((pieces, size)) => {
            let shrunk = plate.size / PRICE_SIZE;
            let line = div()
                .flex()
                .items_center()
                .gap(rems_from_px(STACK_GAP * shrunk))
                .child(number)
                .children(icon(STACK_ICON * shrunk));
            plate_of
                .child(line)
                .child(words(pieces, *size, PIECES_LINE, TEXT_DIM))
        }
    }
}
