//! Reads the game's Runeshape Combinations book off the screen: whether it's open, and which
//! combination each of its rows shows -- so that `ui::remnant_prices` can say what each reward
//! sells for. A remnant of an Expedition opens it with the combinations it can still make; the
//! book of every known one, with tabs and a search box, is laid out the same.
//!
//! Nothing here reads text. A row starts with its runes, each a drawing on a tile, and the runes
//! in order name the combination: the game's own table (`assets/data/rune-recipes.tsv`, built by
//! `packaging/data/generate_rune_recipes.py` from the game's files) has every combination, and
//! the drawing of every rune. So the client's language, its font and its letters don't matter.
//!
//! The book hangs from the screen's top left corner, and the game scales it with its height
//! alone: matched against the game's own page art, a 3840x2160 screen has it pixel for pixel with
//! the page's corner in the screen's (2026-12-24). Everything is compared at one scale, that of a
//! game [`SCALED_HEIGHT`] pixels high, whatever the game's own.
//!
//! - [`BookPlace::sees_book`]: the book is open when the ornament left of its title is where the
//!   page has it. Over 12 captures of the open book at 1440p and 4K it matched 0.94-1.00, and
//!   nowhere else on three screens of the game above 0.70 ([`OPEN_MATCH`]).
//! - [`BookPlace::read_rows`]: a row's first tile is found by its paper's outline down a thin
//!   column ([`TILE_PROFILE`]), then checked by the drawing on it; each tile is scored against
//!   every rune, and the row is the combination whose runes score best together. Tried on 49
//!   captures of the book by several players, 1280x720 to 3840x2160, English and Russian: 400
//!   rows read, those of them somebody had labelled by hand (37 captures' worth) all as labelled,
//!   and 9 refused, whose combinations were of patches before 1.0.
//!
//! The game's tooltip follows the pointer over the runes and covers what's around the row it's on:
//! three rows at a time on the owner's screen (2026-12-25), or the title with its ornament. A row
//! with some of its runes covered can't be told by the rest, which start other combinations as
//! well; but it was read before the tooltip came, and rows don't change one by one. So a look is
//! given what the last one read ([`KnownRows`]), and a row that can't be read stays what it was
//! while something is still in its place; and an open book whose ornament can't be seen is open
//! while it shows a row ([`KnownRows::shows_a_row`]). With a tooltip moved over all of those
//! captures, the game's own among them, no row in 120,000 looks was read as another one.
//!
//! Pure, so it's tested on every target; `platform::lip_watch` hands it the pixels.

use std::ops::Range;
use std::sync::LazyLock;

use poe2_domain::pack_table::{PackTable, TableInUse};

use crate::overlay_layout::PhysicalRect;

/// The height of the game everything is compared at: the 4K art at 3/8, a rune 24 pixels wide.
const SCALED_HEIGHT: f32 = 810.0;
/// A rune's drawing, square.
const RUNE_SIZE: usize = 24;
const RUNE_PIXELS: usize = RUNE_SIZE * RUNE_SIZE;
/// The frame the game draws around the runes a remnant already has, blue, over their drawings: a
/// line along the edges, and a little square in each corner. Neither is compared ([`COMPARED`]).
/// Drawn around each rune of the captures in turn, it hid 17 of the 62 rows with the palest one,
/// Wisdom, and 7 of the 1819 others; with its pixels left out, none (player report #33).
const FRAME_LINE: usize = 1;
const FRAME_CORNER: usize = 4;
/// The pixels of a drawing that are compared, as ones; the frame's are zeros.
static COMPARED: [f32; RUNE_PIXELS] = {
    let mut compared = [0.0; RUNE_PIXELS];
    let mut at = 0;
    while at < RUNE_PIXELS {
        let (x, y) = (from_edge(at % RUNE_SIZE), from_edge(at / RUNE_SIZE));
        if x >= FRAME_LINE && y >= FRAME_LINE && (x >= FRAME_CORNER || y >= FRAME_CORNER) {
            compared[at] = 1.0;
        }
        at += 1;
    }
    compared
};
/// How many they are.
const COMPARED_PIXELS: f32 = {
    let side = RUNE_SIZE - 2 * FRAME_LINE;
    let corner = FRAME_CORNER - FRAME_LINE;
    (side * side - 4 * corner * corner) as f32
};
/// The left edge of a row's first drawing, and how far apart the drawings are.
const FIRST_RUNE_X: f32 = 43.0;
const RUNE_STEP: f32 = 30.375;
/// The most runes a combination has.
const MAX_RUNES: usize = 10;
/// The part of the page the rows' tiles are in: its left and right edges, and its top and bottom,
/// a scrolled list's rows between them.
const PAGE_X: (f32, f32) = (39.0, 346.0);
const PAGE_Y: (f32, f32) = (104.0, 546.0);
/// The right end of the list, its scroll bar included: a narrower game shows no whole row.
const LIST_RIGHT: f32 = 427.0;
/// The page's left margin: from near the game's edge to the rows' paper, which starts at 38.1.
const MARGIN: (f32, f32) = (1.1, 36.8);

/// How far from its place the book is looked for: a capture's rounding.
const SLACK: usize = 2;
/// The least match of the page's ornament that says the book is open.
const OPEN_MATCH: f32 = 0.8;
/// The least match of [`TILE_PROFILE`] that's worth looking for a drawing at.
const PROFILE_MATCH: f32 = 0.7;
/// The least contrast of a stretch of the column, and of a tile, that's compared at all: a blank
/// stretch would match by its noise.
const PROFILE_CONTRAST: f32 = 8.0;
const TILE_CONTRAST: f32 = 2.0;
/// What a drawing's match is weighed from: about what a wrong one reaches at its best.
const WRONG_MATCH: f32 = 0.42;
/// The least match of each of a combination's drawings, and how far ahead of the next combination
/// it must be. Read right, a row's worst drawing matched 0.38 and more, in all but one 0.44 and
/// more, and its lead was 0.24 and more. Of the nine rows the game's table has no combination for,
/// three came to 0.33 and 0.21 at most; the other six clearly show another rune than the one it
/// would take them for ([`Combination::is_refuted`]).
const RUNE_MATCH: f32 = 0.35;
const LEAD: f32 = 0.12;
/// A drawing alone is taken for a rune from here: in what's logged of a row no combination fits,
/// and where a tile clearly shows another rune than a combination has there. In the 400 rows read
/// right every tile matched its own rune best.
const LONE_MATCH: f32 = 0.45;
/// How bright a tile is, to the mean of the rows' first ones or to its own row's first: from 0.80
/// to 1.15 in the 1880 tiles of those rows. There's something over a brighter or a darker one, and
/// what it looks like says nothing.
const TILE_LIGHT: Range<f32> = 0.75..1.25;
/// How even the paper is right after a combination that others go on from, its deviation to a
/// tile's brightness: 0.08 at most in 29 such rows, whose names end well before it. A tile has one
/// of 0.14 and more, and paper with a thirtieth of it covered one of 0.16.
const PAPER_SPREAD: f32 = 0.16;

/// A thin column down the left margin of a row's tile, from [`PROFILE_ABOVE`] pixels above its
/// drawing: the gap between rows, the row's edge, the tile's border, its paper shading off, its
/// lower border, the row's edge, the next gap. The mean of some 300 first tiles of 33 captures, in
/// standard deviations.
const TILE_PROFILE: [f32; 36] = [
    -1.79, -1.69, -1.77, -1.46, -0.28, -0.39, 0.27, 0.99, 1.04, 1.1, 1.12, 1.05, 0.98, 0.93, 0.8,
    0.7, 0.69, 0.67, 0.63, 0.63, 0.62, 0.57, 0.56, 0.5, 0.42, 0.39, 0.23, 0.1, 0.12, -0.4, -1.48,
    -0.66, -0.87, -1.55, -1.47, -1.27,
];
const PROFILE_ABOVE: usize = 6;
/// The column's width.
const PROFILE_WIDTH: usize = 3;
/// How many of a row's first places are looked at for it: the gold frame the book draws around a
/// rune, and the glow around the row under the pointer, each spoil some of them. The remnant's own
/// rune, first in every row and framed, matched 0.68 to 0.78 where the tiles after it matched 0.81
/// and more, under the pointer too. No combination has fewer runes than two, and the paper after
/// the last one shades like a tile's.
const PROFILE_PLACES: usize = 3;
/// How far off the drawing the profile's best place may be: a dark drawing's own shade counts too,
/// and the glow around the row under the pointer moved it by 3.
const OUTLINE_OFF: i32 = 4;
/// Two first tiles are never closer than this.
const ROWS_APART: usize = 10;
/// Nor are two rows' middles closer than this: the book has them 35.6 apart. Nearer than that to
/// where a row was, and not in its place, is a row of a list that has scrolled.
const ROW_HEIGHT: f32 = 30.0;
/// How bright the thin column down a first tile's left margin is at least, to the rows' first
/// tiles: 0.79 of them and more in 99 of 100 of those rows, while the game's tooltip, its text
/// included, comes to 0.51 at most in 99 of 100 places. The column leaves out this much of the
/// drawing's height at both ends.
const START_LIGHT: f32 = 0.65;
const START_INSET: usize = 3;
/// The page where it has no row, to the rows' first tiles: no darker than this, and this even. In
/// those captures it was at 0.33 and more, with a deviation of 0.05 mostly; whatever covers a row
/// is darker, or its text or its edge makes for one of 0.24 and more.
const BARE_LIGHT: f32 = 0.3;
const BARE_SPREAD: f32 = 0.12;

/// How far from the nearer edge the pixel `at` along a drawing is.
const fn from_edge(at: usize) -> usize {
    if at < RUNE_SIZE / 2 {
        at
    } else {
        RUNE_SIZE - 1 - at
    }
}

const DATA: &str = include_str!("../assets/data/rune-recipes.tsv");

static PACK: PackTable<RuneBook<'static>> = PackTable::new();

static BOOK: LazyLock<RuneBook<'static>> = LazyLock::new(|| {
    PACK.take()
        .unwrap_or_else(|| read_table(DATA).expect("rune-recipes.tsv is well-formed"))
});

/// The table in use: the built-in one, or the data pack's ([`use_table`]).
pub fn book() -> &'static RuneBook<'static> {
    &BOOK
}

/// Makes `table`, a data pack's ([`read_table`]), the one in use for the rest of the run. Refused
/// once the table has been read.
pub fn use_table(table: RuneBook<'static>) -> Result<(), TableInUse> {
    PACK.set(table)
}

/// What the book is read by, in a table whose text lives for `'a`.
pub struct RuneBook<'a> {
    ornament: Ornament,
    runes: Vec<Rune<'a>>,
    combinations: Vec<Combination<'a>>,
}

/// The piece of the page that says the book is open: where it is, and how it looks.
struct Ornament {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    /// Its brightness, centred and of length one.
    look: Vec<f32>,
}

struct Rune<'a> {
    id: &'a str,
    /// Its brightness, then its warmth, as [`normalise_drawing`] leaves them.
    look: Vec<f32>,
}

/// Runes in order, and what they make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combination<'a> {
    /// Indices into [`RuneBook::runes`].
    runes: Vec<usize>,
    /// Whether another combination starts with the same runes and goes on.
    starts_longer: bool,
    /// Mostly one. Several for runes the game gives to two rewards at once -- their rows look
    /// alike but for the name -- and for a reward that goes with the area's level.
    pub rewards: Vec<Reward<'a>>,
}

impl Combination<'_> {
    /// Whether the area's level says which of its rewards it gives.
    pub fn goes_by_level(&self) -> bool {
        self.rewards
            .windows(2)
            .any(|pair| pair[0].levels != pair[1].levels)
    }

    /// Whether one of a row's `tiles` clearly shows another rune than this has there, or one where
    /// this has none left; tiles are as bright as `light`.
    fn is_refuted(&self, tiles: &[Tile], light: f32) -> bool {
        tiles.iter().enumerate().any(|(place, tile)| {
            let own = self.runes.get(place).map_or(0.0, |&rune| tile.scores[rune]);
            tile.rune(light)
                .is_some_and(|shown| tile.scores[shown] - own >= LEAD)
        })
    }
}

/// What a combination gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reward<'a> {
    pub count: u32,
    /// Its metadata id; `None` when it isn't one item, such as a random unique.
    pub item: Option<&'a str>,
    /// Its English name.
    pub name: &'a str,
    /// The area levels it's offered at, both included.
    pub levels: (u32, u32),
    /// For a cut skill gem, its level: 0 when the game names none.
    pub gem: Option<u32>,
}

/// Reads a table of `packaging/data/generate_rune_recipes.py`'s, whose module doc says what its
/// rows are. An error names the first row that isn't one of them, or what the table lacks.
pub fn read_table(table: &str) -> Result<RuneBook<'_>, String> {
    let mut ornament = None;
    let mut runes: Vec<Rune> = Vec::new();
    let mut combinations: Vec<Combination> = Vec::new();
    for (number, row) in table.lines().enumerate() {
        let bad = |what: &str| format!("line {}: {what}", number + 1);
        let fields: Vec<&str> = row.split('\t').collect();
        match fields[..] {
            ["page", x, y, width, height, pixels] => {
                let number = |field: &str| field.parse::<usize>().map_err(|_| bad("a bad number"));
                let (x, y) = (number(x)?, number(y)?);
                let (width, height) = (number(width)?, number(height)?);
                // It's looked for a little around its place too.
                if x < SLACK || y < SLACK {
                    return Err(bad("a piece at the screen's very edge"));
                }
                let mut look = bytes(pixels, width * height).ok_or_else(|| bad("a bad picture"))?;
                if !normalise(&mut look, PROFILE_CONTRAST) {
                    return Err(bad("a blank picture"));
                }
                ornament = Some(Ornament {
                    x,
                    y,
                    width,
                    height,
                    look,
                });
            }
            ["rune", id, brightness, warmth] => {
                let picture = |field| bytes(field, RUNE_PIXELS).ok_or_else(|| bad("a bad picture"));
                let mut look = picture(brightness)?;
                // Written halved.
                look.extend(picture(warmth)?.into_iter().map(|warmth| 2.0 * warmth));
                if id.is_empty() || !normalise_drawing(&mut look) {
                    return Err(bad("a rune without a name or a drawing"));
                }
                runes.push(Rune { id, look });
            }
            ["recipe", ids, count, item, name, lowest, highest, gem] => {
                let number = |field: &str| field.parse::<u32>().map_err(|_| bad("a bad number"));
                let sequence = ids
                    .split(',')
                    .map(|id| runes.iter().position(|rune| rune.id == id))
                    .collect::<Option<Vec<usize>>>()
                    .filter(|sequence| sequence.len() <= MAX_RUNES)
                    .ok_or_else(|| bad("runes the table doesn't draw"))?;
                let reward = Reward {
                    count: number(count)?,
                    item: Some(item).filter(|item| !item.is_empty()),
                    name,
                    levels: (number(lowest)?, number(highest)?),
                    gem: match gem {
                        "" => None,
                        level => Some(number(level)?),
                    },
                };
                match combinations
                    .iter_mut()
                    .find(|known| known.runes == sequence)
                {
                    Some(known) => known.rewards.push(reward),
                    None => combinations.push(Combination {
                        runes: sequence,
                        starts_longer: false,
                        rewards: vec![reward],
                    }),
                }
            }
            _ => return Err(bad(&format!("{} fields", fields.len()))),
        }
    }
    if combinations.is_empty() {
        return Err("no combinations".to_owned());
    }
    for index in 0..combinations.len() {
        let runes = &combinations[index].runes;
        combinations[index].starts_longer = combinations
            .iter()
            .any(|other| other.runes.len() > runes.len() && other.runes.starts_with(runes));
    }
    Ok(RuneBook {
        ornament: ornament.ok_or("no page")?,
        runes,
        combinations,
    })
}

/// The `count` bytes `text` writes in hex.
fn bytes(text: &str, count: usize) -> Option<Vec<f32>> {
    if !text.is_ascii() || text.len() != 2 * count {
        return None;
    }
    (0..count)
        .map(|index| u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok())
        .map(|byte| byte.map(f32::from))
        .collect()
}

/// Centres `values` and scales them to length one; whether they have the contrast for that: a
/// standard deviation of at least `contrast`.
fn normalise(values: &mut [f32], contrast: f32) -> bool {
    let count = values.len() as f32;
    let mean = values.iter().sum::<f32>() / count;
    values.iter_mut().for_each(|value| *value -= mean);
    to_length_one(values, contrast * count.sqrt())
}

/// Centres each plane of a drawing's `look`, its brightness and its warmth, over the pixels that
/// are compared ([`COMPARED`]), leaves the others out, and scales the whole to length one; whether
/// it has the contrast for that.
fn normalise_drawing(look: &mut [f32]) -> bool {
    for plane in look.as_chunks_mut::<RUNE_PIXELS>().0 {
        let mean = dot(plane, &COMPARED) / COMPARED_PIXELS;
        for (value, compared) in plane.iter_mut().zip(&COMPARED) {
            *value = (*value - mean) * compared;
        }
    }
    to_length_one(look, TILE_CONTRAST * (2.0 * COMPARED_PIXELS).sqrt())
}

/// Scales `values` to length one, unless they are shorter than `least`.
fn to_length_one(values: &mut [f32], least: f32) -> bool {
    let length = dot(values, values).sqrt();
    if length < least {
        return false;
    }
    values.iter_mut().for_each(|value| *value /= length);
    true
}

/// The sum of products, eight at a time: written so that the compiler vectorises it.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    let ((a_chunks, a_rest), (b_chunks, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    for (a, b) in a_chunks.iter().zip(b_chunks) {
        for lane in 0..8 {
            lanes[lane] += a[lane] * b[lane];
        }
    }
    lanes.iter().sum::<f32>() + rest
}

/// A row of the open book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookRow {
    /// Its index in the table in use ([`RuneBook::combination`]).
    pub combination: usize,
    /// The middle of its runes down the screen, in physical pixels.
    pub middle: i32,
    pub seen: Seen,
}

/// How much of a row a look saw. What it couldn't read is as an earlier look read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// All its runes.
    Whole,
    /// Its left edge: something covers runes of it, but not the page's margin beside it.
    Start,
    /// Nothing: something covers that too.
    Nothing,
}

/// What a look at the open book reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookRows {
    /// Top to bottom.
    pub rows: Vec<BookRow>,
    /// The runes of rows no combination of the table fits, by id: the table is older than the
    /// game, or something has covered part of the row since the book opened.
    pub unknown: Vec<String>,
}

/// What the last look at the open book read, for the next one to go by; nothing before the first.
#[derive(Default)]
pub struct KnownRows {
    rows: Vec<BookRow>,
    /// How bright tiles are, by the first ones of the rows read whole last: what's in a row's
    /// place is told by it.
    light: Option<f32>,
    /// Whether the look saw a row whole, or the first rune of one it couldn't read in its place.
    shows_a_row: bool,
}

impl KnownRows {
    /// Whether the look saw a row's runes, which nothing but the open book has: all of a row's, or
    /// the first ones of a row an earlier look read.
    pub fn shows_a_row(&self) -> bool {
        self.shows_a_row
    }
}

/// A row as one look alone reads it.
struct Read {
    /// `BookRow::middle`.
    middle: i32,
    tiles: Vec<Tile>,
    /// What its runes make, if they show it.
    combination: Option<usize>,
}

impl RuneBook<'_> {
    /// The combination a [`BookRow`] shows.
    pub fn combination(&self, index: usize) -> Option<&Combination<'_>> {
        self.combinations.get(index)
    }
}

/// Where the book is in a game of a given place and size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BookPlace {
    game: PhysicalRect,
    /// Physical pixels to a pixel of the scale everything is compared at.
    step: f32,
}

impl BookPlace {
    /// For a game whose client area is `game`; `None` for one too narrow for the book.
    pub fn in_game(game: PhysicalRect) -> Option<BookPlace> {
        let step = game.height as f32 / SCALED_HEIGHT;
        (step > 0.0 && LIST_RIGHT * step < game.width as f32).then_some(BookPlace { game, step })
    }

    /// The part of the screen [`BookPlace::sees_book`] looks at.
    pub fn sign(&self, book: &RuneBook) -> PhysicalRect {
        let Ornament {
            x,
            y,
            width,
            height,
            ..
        } = book.ornament;
        self.physical(
            (x - SLACK) as f32,
            (y - SLACK) as f32,
            (x + width + SLACK) as f32,
            (y + height + SLACK) as f32,
        )
    }

    /// The part of the screen [`BookPlace::read_rows`] reads.
    pub fn page(&self) -> PhysicalRect {
        self.physical(PAGE_X.0, PAGE_Y.0, PAGE_X.1, PAGE_Y.1)
    }

    /// Across the page's left margin, in physical screen pixels: nothing of the book is there,
    /// and nothing here reads it, so what the app draws over it doesn't get in its own way.
    pub fn margin(&self) -> Range<i32> {
        let across = |scaled: f32| self.game.x + (scaled * self.step).round() as i32;
        across(MARGIN.0)..across(MARGIN.1)
    }

    /// Where the list of rows starts and ends down the screen, in physical pixels: what's
    /// scrolled past isn't on screen.
    pub fn list(&self) -> Range<i32> {
        let page = self.page();
        page.y..page.y + page.height
    }

    /// Physical pixels to a pixel of a 1080-row game.
    pub fn hud_pixel(&self) -> f32 {
        self.game.height as f32 / 1080.0
    }

    /// The physical rect around a scaled one, every pixel it touches.
    fn physical(&self, left: f32, top: f32, right: f32, bottom: f32) -> PhysicalRect {
        let (x, y) = (
            (left * self.step).floor() as i32,
            (top * self.step).floor() as i32,
        );
        PhysicalRect {
            x: self.game.x + x,
            y: self.game.y + y,
            width: (right * self.step).ceil() as i32 - x,
            height: (bottom * self.step).ceil() as i32 - y,
        }
    }

    /// Whether the book is open, from [`BookPlace::sign`]'s pixels.
    pub fn sees_book(&self, book: &RuneBook, bgra: &[u8]) -> bool {
        let ornament = &book.ornament;
        let (width, height) = (ornament.width, ornament.height);
        let origin = (ornament.x - SLACK, ornament.y - SLACK);
        let size = (width + 2 * SLACK, height + 2 * SLACK);
        let Some(view) = self.scaled(self.sign(book), bgra, origin, size) else {
            return false;
        };
        let mut look = Vec::with_capacity(width * height);
        (0..=2 * SLACK).any(|top| {
            (0..=2 * SLACK).any(|left| {
                look.clear();
                for row in top..top + height {
                    let start = row * view.width + left;
                    look.extend_from_slice(&view.brightness[start..start + width]);
                }
                normalise(&mut look, PROFILE_CONTRAST) && dot(&look, &ornament.look) >= OPEN_MATCH
            })
        })
    }

    /// The rows the open book has, from [`BookPlace::page`]'s pixels: those it shows whole, and of
    /// those `known` from the last look, the ones that something covers part of or all.
    pub fn read_rows(&self, book: &RuneBook, bgra: &[u8], known: &mut KnownRows) -> BookRows {
        const HALF: f32 = RUNE_SIZE as f32 / 2.0;
        let origin = (PAGE_X.0 as usize, PAGE_Y.0 as usize);
        let size = (
            (PAGE_X.1 - PAGE_X.0) as usize,
            (PAGE_Y.1 - PAGE_Y.0) as usize,
        );
        let mut found = BookRows::default();
        let Some(view) = self.scaled(self.page(), bgra, origin, size) else {
            return found;
        };
        let reads: Vec<Read> = view
            .first_tiles()
            .into_iter()
            .map(|top| {
                let (tiles, top) = view.tiles(book, top);
                let middle = (origin.1 + top) as f32 + HALF;
                Read {
                    middle: self.game.y + (middle * self.step).round() as i32,
                    combination: book.fits(&tiles),
                    tiles,
                }
            })
            .collect();
        let whole = || reads.iter().filter(|read| read.combination.is_some());
        let count = whole().count();
        if count > 0 {
            let sum: f32 = whole().map(|read| read.tiles[0].light).sum();
            known.light = Some(sum / count as f32);
        }
        let light = |read: &Read| known.light.unwrap_or(read.tiles[0].light);
        let apart =
            |was: &BookRow, read: &Read| (was.middle - read.middle).abs() as f32 / self.step;
        let same_place = |was: &BookRow, read: &Read| apart(was, read) < ROWS_APART as f32;
        // Rows come and go together: once one is another, or lies between where two were, the list
        // is another or has scrolled, and what was read of it says nothing.
        let moved = known.rows.iter().any(|was| {
            reads.iter().any(|read| {
                if same_place(was, read) {
                    !book.may_be(read, was.combination, light(read))
                } else {
                    apart(was, read) < ROW_HEIGHT && !book.lone_runes(read, light(read)).is_empty()
                }
            })
        });
        if moved {
            known.rows.clear();
        }
        known.shows_a_row = count > 0
            || known.rows.iter().any(|was| {
                reads.iter().any(|read| {
                    same_place(was, read) && !book.lone_runes(read, light(read)).is_empty()
                })
            });
        for read in &reads {
            if let Some(combination) = read.combination {
                found.rows.push(BookRow {
                    combination,
                    middle: read.middle,
                    seen: Seen::Whole,
                });
            } else if !known.rows.iter().any(|was| same_place(was, read)) {
                let runes = book.lone_runes(read, light(read));
                // One tile alone that looks like a rune is the page's own scribbles.
                if runes.len() > 1 {
                    let ids: Vec<&str> = runes.iter().map(|&rune| book.runes[rune].id).collect();
                    found.unknown.push(ids.join(","));
                }
            }
        }
        for was in &known.rows {
            if whole().any(|read| same_place(was, read)) {
                continue;
            }
            let top = (was.middle - self.game.y) as f32 / self.step - HALF - origin.1 as f32;
            let still = known
                .light
                .and_then(|light| view.unread_row(top.round() as i32, light));
            found
                .rows
                .extend(still.map(|seen| BookRow { seen, ..*was }));
        }
        found.rows.sort_unstable_by_key(|row| row.middle);
        known.rows.clone_from(&found.rows);
        found
    }

    /// `bgra`, the pixels of the physical `rect`, as the `size` scaled pixels from `origin`:
    /// `None` if there are fewer than the rect has.
    fn scaled(
        &self,
        rect: PhysicalRect,
        bgra: &[u8],
        origin: (usize, usize),
        size: (usize, usize),
    ) -> Option<Scaled> {
        let (width, height) = (rect.width as usize, rect.height as usize);
        if bgra.len() < width * height * 4 {
            return None;
        }
        let columns = spans(origin.0, size.0, self.step, rect.x - self.game.x, width);
        let rows = spans(origin.1, size.1, self.step, rect.y - self.game.y, height);
        let mut brightness = Vec::with_capacity(size.0 * size.1);
        let mut warmth = Vec::with_capacity(size.0 * size.1);
        // Down first: a whole row of bytes at a time, which the compiler vectorises.
        let mut sums = vec![0.0f32; width * 4];
        for (first, weights) in &rows {
            sums.fill(0.0);
            for (row, weight) in (*first..).zip(weights) {
                let bytes = &bgra[row * width * 4..(row + 1) * width * 4];
                for (sum, byte) in sums.iter_mut().zip(bytes) {
                    *sum += weight * f32::from(*byte);
                }
            }
            for (first, weights) in &columns {
                let mut pixel = [0.0f32; 3];
                for (column, weight) in (*first..).zip(weights) {
                    for (channel, value) in pixel.iter_mut().enumerate() {
                        *value += weight * sums[column * 4 + channel];
                    }
                }
                let [blue, green, red] = pixel;
                brightness.push(0.299 * red + 0.587 * green + 0.114 * blue);
                warmth.push(red - blue);
            }
        }
        Some(Scaled {
            width: size.0,
            height: size.1,
            brightness,
            warmth,
        })
    }
}

/// For each of the `count` scaled pixels from `first` along one axis, the physical pixels it
/// covers -- `step` of them to a scaled one, of `length` from `start` -- and each one's share.
fn spans(
    first: usize,
    count: usize,
    step: f32,
    start: i32,
    length: usize,
) -> Vec<(usize, Vec<f32>)> {
    (first..first + count)
        .map(|index| {
            let from = (index as f32 * step - start as f32).clamp(0.0, length as f32 - 1.0);
            let to = (from + step).min(length as f32);
            let covered = from as usize..(to.ceil() as usize).max(from as usize + 1);
            let share =
                |pixel: usize| (to.min(pixel as f32 + 1.0) - from.max(pixel as f32)).max(0.0);
            let weights = covered.clone().map(|pixel| share(pixel) / (to - from));
            (covered.start, weights.collect())
        })
        .collect()
}

/// A part of the screen at the scale everything is compared at.
struct Scaled {
    width: usize,
    height: usize,
    /// Per pixel, rows top to bottom; warmth is red less blue.
    brightness: Vec<f32>,
    warmth: Vec<f32>,
}

/// One place of a row, where a tile is or its paper goes on.
struct Tile {
    /// How well each rune's drawing matches it.
    scores: Vec<f32>,
    /// Its mean brightness, and the standard deviation of it.
    light: f32,
    spread: f32,
}

impl Tile {
    /// Whether nothing is over it, tiles being as bright as `light`.
    fn is_clear(&self, light: f32) -> bool {
        TILE_LIGHT.contains(&(self.light / light))
    }

    /// The rune it shows on its own, if it shows one, tiles being as bright as `light`.
    fn rune(&self, light: f32) -> Option<usize> {
        let (rune, &score) = self
            .scores
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.total_cmp(b))?;
        (score >= LONE_MATCH && self.is_clear(light)).then_some(rune)
    }

    /// Whether it's the paper that goes on after a row's last rune, with nothing over it, tiles
    /// being as bright as `light`.
    fn is_paper(&self, light: f32) -> bool {
        self.is_clear(light)
            && self.spread < PAPER_SPREAD * light
            && self.scores.iter().all(|&score| score < RUNE_MATCH)
    }
}

impl Scaled {
    /// The tops of the drawings that may be a row's first.
    fn first_tiles(&self) -> Vec<usize> {
        let mut profile = TILE_PROFILE;
        normalise(&mut profile, 0.0);
        let mut matches = vec![0.0f32; (self.height + 1).saturating_sub(profile.len())];
        let mut column = Vec::with_capacity(self.height);
        for place in 0..PROFILE_PLACES {
            let left = (FIRST_RUNE_X - PAGE_X.0 + place as f32 * RUNE_STEP) as usize;
            column.clear();
            column.extend((0..self.height).map(|row| {
                let start = row * self.width + left;
                let across = &self.brightness[start..start + PROFILE_WIDTH];
                across.iter().sum::<f32>() / PROFILE_WIDTH as f32
            }));
            for (best, window) in matches.iter_mut().zip(column.windows(profile.len())) {
                let mut window: [f32; TILE_PROFILE.len()] =
                    window.try_into().expect("a window of the profile's length");
                if normalise(&mut window, PROFILE_CONTRAST) {
                    *best = best.max(dot(&window, &profile));
                }
            }
        }
        (0..matches.len())
            .filter(|&at| {
                let near = at.saturating_sub(ROWS_APART)..(at + ROWS_APART + 1).min(matches.len());
                matches[at] >= PROFILE_MATCH && matches[near].iter().all(|&m| m <= matches[at])
            })
            .map(|at| at + PROFILE_ABOVE)
            .collect()
    }

    /// Every rune's match on each tile of the row whose first drawing's top is about `top`, up to
    /// and with the first place that has no tile; and where that top is.
    fn tiles(&self, book: &RuneBook, top: usize) -> (Vec<Tile>, usize) {
        let first = FIRST_RUNE_X - PAGE_X.0;
        // The first tile settles how the row lies against the scaled pixels; the rest are looked
        // for level with it.
        let mut lies = (0i32, 0i32);
        let mut best = -1.0f32;
        let mut tiles: Vec<Tile> = Vec::with_capacity(MAX_RUNES + 1);
        let mut scores = vec![0.0f32; book.runes.len()];
        for down in -OUTLINE_OFF..=OUTLINE_OFF {
            for along in -1..=1 {
                let at = (first as i32 + along, top as i32 + down);
                let reached = self.score(book, at, &mut scores);
                if reached > best {
                    best = reached;
                    lies = (along, down);
                }
            }
        }
        tiles.push(self.tile((first as i32 + lies.0, top as i32 + lies.1), scores));
        for index in 1..=MAX_RUNES {
            let mut scores = vec![0.0f32; book.runes.len()];
            let left = (first + index as f32 * RUNE_STEP).round() as i32 + lies.0;
            for along in -1..=1 {
                self.score(book, (left + along, top as i32 + lies.1), &mut scores);
            }
            let ends = scores.iter().all(|&score| score < RUNE_MATCH);
            tiles.push(self.tile((left, top as i32 + lies.1), scores));
            if ends {
                break;
            }
        }
        (tiles, top.saturating_add_signed(lies.1 as isize))
    }

    /// The place of a drawing from `at` on, the runes matching it as `scores` say: dark past the
    /// edges.
    fn tile(&self, at: (i32, i32), scores: Vec<f32>) -> Tile {
        let (light, spread) = self.shade(at, (RUNE_SIZE, RUNE_SIZE)).unwrap_or_default();
        Tile {
            scores,
            light,
            spread,
        }
    }

    /// The mean brightness of the `size` pixels from `at` on, and its standard deviation; `None`
    /// past the edges.
    fn shade(&self, at: (i32, i32), size: (usize, usize)) -> Option<(f32, f32)> {
        let (left, top) = self.whole(at, size)?;
        let (mut sum, mut squares) = (0.0f32, 0.0f32);
        for row in top..top + size.1 {
            let start = row * self.width + left;
            for value in &self.brightness[start..start + size.0] {
                sum += value;
                squares += value * value;
            }
        }
        let count = (size.0 * size.1) as f32;
        let mean = sum / count;
        Some((mean, (squares / count - mean * mean).max(0.0).sqrt()))
    }

    /// What shows of a row that can't be read, where its first drawing's top was at `top`, tiles
    /// being as bright as `light`: `None` for the bare page.
    fn unread_row(&self, top: i32, light: f32) -> Option<Seen> {
        let left = (FIRST_RUNE_X - PAGE_X.0) as i32;
        let start = (left, top + START_INSET as i32);
        let start = self.shade(start, (PROFILE_WIDTH, RUNE_SIZE - 2 * START_INSET));
        if start.is_some_and(|(edge, _)| edge >= START_LIGHT * light) {
            return Some(Seen::Start);
        }
        let (place, spread) = self.shade((left, top), (RUNE_SIZE, RUNE_SIZE))?;
        (place < BARE_LIGHT * light || spread > BARE_SPREAD * light).then_some(Seen::Nothing)
    }

    /// `at` as the top left corner of `size` pixels all of which are here.
    fn whole(&self, at: (i32, i32), size: (usize, usize)) -> Option<(usize, usize)> {
        let (left, top) = (usize::try_from(at.0).ok()?, usize::try_from(at.1).ok()?);
        (left + size.0 <= self.width && top + size.1 <= self.height).then_some((left, top))
    }

    /// Raises each of `scores` to its rune's match on the drawing whose top left corner is at
    /// `at`, if that's better, and gives the best match there.
    fn score(&self, book: &RuneBook, at: (i32, i32), scores: &mut [f32]) -> f32 {
        let Some((left, top)) = self.whole(at, (RUNE_SIZE, RUNE_SIZE)) else {
            return 0.0;
        };
        let mut look = [0.0f32; 2 * RUNE_PIXELS];
        for (plane, look) in [&self.brightness, &self.warmth]
            .into_iter()
            .zip(look.as_chunks_mut::<RUNE_PIXELS>().0)
        {
            for (row, look) in look.as_chunks_mut::<RUNE_SIZE>().0.iter_mut().enumerate() {
                let start = (top + row) * self.width + left;
                look.copy_from_slice(&plane[start..start + RUNE_SIZE]);
            }
        }
        if !normalise_drawing(&mut look) {
            return 0.0;
        }
        let mut best = 0.0f32;
        for (rune, score) in book.runes.iter().zip(scores) {
            let reached = dot(&look, &rune.look);
            *score = score.max(reached);
            best = best.max(reached);
        }
        best
    }
}

impl RuneBook<'_> {
    /// The combination whose runes `tiles` show, if one clearly fits best. A combination that
    /// stops where a rune still shows is held back by how clearly it shows: many combinations
    /// start as another one ends. One that others go on from is only taken where the row's paper
    /// plainly goes on after it: with something over the runes there, it may be any of them.
    fn fits(&self, tiles: &[Tile]) -> Option<usize> {
        let shows: Vec<f32> = tiles
            .iter()
            .map(|tile| {
                let (mut best, mut next) = (0.0f32, 0.0f32);
                for &score in &tile.scores {
                    if score > best {
                        (best, next) = (score, best);
                    } else {
                        next = next.max(score);
                    }
                }
                best - next
            })
            .collect();
        let (mut best, mut next) = ((f32::MIN, 0), f32::MIN);
        for (index, combination) in self.combinations.iter().enumerate() {
            if combination.runes.len() > tiles.len() {
                continue;
            }
            let fit = combination
                .runes
                .iter()
                .zip(tiles)
                .map(|(&rune, tile)| tile.scores[rune] - WRONG_MATCH)
                .sum::<f32>()
                - shows.get(combination.runes.len()).copied().unwrap_or(0.0);
            if fit > best.0 {
                next = best.0;
                best = (fit, index);
            } else {
                next = next.max(fit);
            }
        }
        let (fit, index) = best;
        let combination = self.combinations.get(index)?;
        let light = tiles[0].light;
        let all_match = combination
            .runes
            .iter()
            .zip(tiles)
            .all(|(&rune, tile)| tile.scores[rune] >= RUNE_MATCH && tile.is_clear(light));
        let ends = !combination.starts_longer
            || tiles
                .get(combination.runes.len())
                .is_none_or(|after| after.is_paper(light));
        (all_match && ends && fit - next >= LEAD && !combination.is_refuted(tiles, light))
            .then_some(index)
    }

    /// The runes a row's tiles show each on its own, up to the first that shows none; tiles are as
    /// bright as `light`.
    fn lone_runes(&self, read: &Read, light: f32) -> Vec<usize> {
        read.tiles
            .iter()
            .map_while(|tile| tile.rune(light))
            .collect()
    }

    /// Whether `read` may be a row of `combination`: it was read as that, or couldn't be read and
    /// nothing it shows is against that; tiles are as bright as `light`.
    fn may_be(&self, read: &Read, combination: usize, light: f32) -> bool {
        if let Some(made) = read.combination {
            return made == combination;
        }
        !self.combinations[combination].is_refuted(&read.tiles, light)
    }
}

#[cfg(test)]
mod tests {
    use image::RgbaImage;
    use image::imageops::{self, FilterType};

    use super::*;

    /// The owner's 3840x2160 game, 2026-12-24, his Russian client: a remnant's book from the
    /// screen's (100, 200) on, and what each of its rows reads. In the last one every first tile
    /// has a gold frame, and the pointer is on the Rune of the Hunt.
    const SHOTS: [(&str, &[(&str, i32)]); 3] = [
        (
            "toxic",
            &[
                ("Void Flux", 343),
                ("Ancient Rune of Decay", 505),
                ("Ancient Rune of Discovery", 600),
                ("Ancient Rune of Shattering", 695),
                ("Ancient Rune of the Titan", 790),
                ("Ancient Rune of Mechanism", 885),
                ("Ancient Rune of Detonation", 980),
                ("Unique Jewellery", 1075),
            ],
        ),
        (
            "arcane",
            &[
                ("Ancient Rune of Witchcraft", 343),
                ("Rune of Reach", 438),
                ("Rune of Foundations", 533),
                ("Rune of Renown", 628),
                ("Lesser Ward Rune", 723),
                ("Lesser Mind Rune", 818),
                ("Artificer's Orb", 913),
            ],
        ),
        (
            "hovered",
            &[
                ("Ancient Rune of Control", 343),
                ("Rune of Accumulation", 438),
                ("Rune of Liberation", 533),
                ("Rune of the Hunt", 628),
                ("Thaumaturgic Flux (Level 10)", 723),
                ("Adaptive Alloy", 818),
                ("Regal Orb", 913),
            ],
        ),
    ];
    const SHOT_CORNER: (f32, f32) = (100.0, 200.0);

    fn shot(name: &str) -> RgbaImage {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/rune_book")
            .join(format!("{name}.png"));
        image::open(&path)
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()))
            .into_rgba8()
    }

    /// A 16:9 game `height` pixels high whose client area starts at (`x`, `y`) of the desktop.
    fn game(height: i32, x: i32, y: i32) -> PhysicalRect {
        PhysicalRect {
            x,
            y,
            width: height * 16 / 9,
            height,
        }
    }

    /// What a capture of `rect` holds with `shot` on the screen of `game`: black around the shot.
    fn capture(shot: &RgbaImage, game: PhysicalRect, rect: PhysicalRect) -> Vec<u8> {
        let scale = game.height as f32 / 2160.0;
        let corner = (
            game.x + (SHOT_CORNER.0 * scale).round() as i32,
            game.y + (SHOT_CORNER.1 * scale).round() as i32,
        );
        let mut bgra = Vec::new();
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                let pixel = u32::try_from(x - corner.0)
                    .ok()
                    .zip(u32::try_from(y - corner.1).ok())
                    .and_then(|(x, y)| shot.get_pixel_checked(x, y))
                    .map_or([0; 4], |pixel| pixel.0);
                let [red, green, blue, alpha] = pixel;
                bgra.extend([blue, green, red, alpha]);
            }
        }
        bgra
    }

    /// What a look reads that has none before it.
    fn read_anew(place: &BookPlace, book: &RuneBook, bgra: &[u8]) -> BookRows {
        place.read_rows(book, bgra, &mut KnownRows::default())
    }

    fn names(book: &RuneBook, rows: &BookRows) -> Vec<String> {
        rows.rows
            .iter()
            .map(|row| {
                book.combinations[row.combination].rewards[0]
                    .name
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn a_real_book_is_read_row_by_row_at_every_resolution() {
        let book = read_table(DATA).unwrap();
        for (name, expected) in SHOTS {
            let original = shot(name);
            for height in [2160, 1600, 1440, 1200, 1080, 900, 768, 720] {
                let scale = height as f32 / 2160.0;
                let shot = imageops::resize(
                    &original,
                    (original.width() as f32 * scale).round() as u32,
                    (original.height() as f32 * scale).round() as u32,
                    FilterType::Triangle,
                );
                // Windowed on a second monitor: the client area's corner isn't the desktop's.
                let game = game(height, -1500, 37);
                let place = BookPlace::in_game(game).unwrap();
                assert!(
                    place.sees_book(&book, &capture(&shot, game, place.sign(&book))),
                    "{name} at {height}"
                );
                let read_from = place.sign(&book).x.min(place.page().x);
                assert!(place.margin().end <= read_from, "{name} at {height}");
                let rows = read_anew(&place, &book, &capture(&shot, game, place.page()));
                let wanted: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
                assert_eq!(names(&book, &rows), wanted, "{name} at {height}");
                assert_eq!(rows.unknown, Vec::<String>::new(), "{name} at {height}");
                for (row, (_, middle)) in rows.rows.iter().zip(expected) {
                    let off = (row.middle - game.y) as f32 / scale - *middle as f32;
                    assert!(off.abs() <= 4.0, "{name} at {height}: {row:?} is {off} off");
                }
            }
        }
    }

    /// Draws the game's blue frame around the rune at `place` of each of `shot`'s rows, whose
    /// middles are `middles`, as it does around the runes a remnant already has.
    fn frame_runes(shot: &mut RgbaImage, place: usize, middles: impl Iterator<Item = i32>) {
        const SCALE: f32 = 2160.0 / SCALED_HEIGHT;
        let side = (RUNE_SIZE as f32 * SCALE) as i32;
        let (line, corner) = (3, 11);
        let left = (FIRST_RUNE_X + place as f32 * RUNE_STEP) * SCALE - SHOT_CORNER.0;
        for middle in middles {
            let top = middle - side / 2 - SHOT_CORNER.1 as i32;
            for y in 0..side {
                for x in 0..side {
                    let (across, down) = (x.min(side - 1 - x), y.min(side - 1 - y));
                    let on_line = across.min(down) < line;
                    let on_corner = across.max(down) < corner && across.max(down) >= corner - line;
                    if on_line || on_corner {
                        // Lighter at the top, as the game's.
                        let blue = if y < side / 2 {
                            [84, 196, 226]
                        } else {
                            [72, 112, 176]
                        };
                        let [red, green, blue] = blue;
                        let pixel = image::Rgba([red, green, blue, 255]);
                        shot.put_pixel((left as i32 + x) as u32, (top + y) as u32, pixel);
                    }
                }
            }
        }
    }

    #[test]
    fn a_row_is_read_with_the_games_frame_around_any_of_its_runes() {
        // Player report #33, 2027-01-02, a 1920x1080 game: three books showed no price till the
        // pointer was on their rows. The remnant already had their last rune, Wisdom.
        let book = read_table(DATA).unwrap();
        for (name, expected) in SHOTS {
            let original = shot(name);
            let wanted: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
            for place in 0..4 {
                let mut framed = original.clone();
                // A row with fewer runes has the frame on its bare paper, where it's no rune.
                let runes = |name: &str| {
                    let gives = |known: &&Combination| known.rewards[0].name == name;
                    book.combinations.iter().find(gives).unwrap().runes.len()
                };
                let rows = expected.iter().filter(|(name, _)| runes(name) > place);
                frame_runes(&mut framed, place, rows.map(|(_, middle)| *middle));
                for height in [2160, 1080, 768] {
                    let scale = height as f32 / 2160.0;
                    let shot = imageops::resize(
                        &framed,
                        (original.width() as f32 * scale).round() as u32,
                        (original.height() as f32 * scale).round() as u32,
                        FilterType::Triangle,
                    );
                    let game = game(height, 0, 0);
                    let page = BookPlace::in_game(game).unwrap();
                    let rows = read_anew(&page, &book, &capture(&shot, game, page.page()));
                    let at = format!("{name} at {height}, rune {} framed", place + 1);
                    assert_eq!(names(&book, &rows), wanted, "{at}");
                }
            }
        }
    }

    #[test]
    fn a_scrolled_book_gives_the_rows_it_shows_whole() {
        let book = read_table(DATA).unwrap();
        let game = game(2160, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        let (name, expected) = SHOTS[0];
        // The rows slid up by a row and a half under the title, which hides what's above y 300.
        let mut shot = shot(name);
        let rows = imageops::crop_imm(&shot, 0, 100, shot.width(), shot.height() - 100).to_image();
        let hidden = 165 + 142 - 100;
        let slid = imageops::crop_imm(&rows, 0, hidden, rows.width(), rows.height() - hidden);
        imageops::replace(&mut shot, &slid.to_image(), 0, 100);
        let cut = shot.height() - hidden;
        for (_, y, pixel) in shot.enumerate_pixels_mut() {
            if y >= cut {
                pixel.0 = [80, 75, 62, 255];
            }
        }
        let rows = read_anew(&place, &book, &capture(&shot, game, place.page()));
        let wanted: Vec<&str> = expected[2..].iter().map(|(name, _)| *name).collect();
        assert_eq!(names(&book, &rows), wanted);
        let slid = expected[2].1 - hidden as i32;
        assert!(
            (rows.rows[0].middle - slid).abs() <= 2,
            "{:?}",
            rows.rows[0]
        );
    }

    #[test]
    fn a_closed_book_is_not_seen_and_a_covered_row_is_not_guessed() {
        let book = read_table(DATA).unwrap();
        let game = game(1440, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        let blank = |rect: PhysicalRect, byte| vec![byte; (rect.width * rect.height * 4) as usize];
        for byte in [0, 90, 255] {
            assert!(!place.sees_book(&book, &blank(place.sign(&book), byte)));
            let rows = read_anew(&place, &book, &blank(place.page(), byte));
            assert_eq!(rows, BookRows::default());
        }
        // Fewer bytes than the capture has pixels: read as nothing.
        assert!(!place.sees_book(&book, &[0; 16]));

        // Something over every row from its third rune on, a tooltip or a white window: the runes
        // left of it are a shorter combination's too. Only a row whose two runes are all it has,
        // and that no longer one starts with, can be told.
        let (name, expected) = SHOTS[1];
        let game = self::game(2160, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        for cover in [[20, 20, 24, 255], [250, 250, 250, 255]] {
            let mut covered = shot(name);
            for (x, _, pixel) in covered.enumerate_pixels_mut() {
                if x > 170 {
                    pixel.0 = cover;
                }
            }
            let rows = read_anew(&place, &book, &capture(&covered, game, place.page()));
            for (row, name) in rows.rows.iter().zip(names(&book, &rows)) {
                assert!(
                    expected[4..]
                        .iter()
                        .any(|(told, middle)| *told == name && (row.middle - middle).abs() <= 4),
                    "{name} at {}",
                    row.middle
                );
            }
        }
    }

    /// `shot` on a screen `height` pixels high, with the game's tooltip over it from `left` on and
    /// from `top` to `bottom` of the owner's: what's behind shows through a little, and there's
    /// text on it.
    fn under_tooltip(
        shot: &RgbaImage,
        height: i32,
        left: i32,
        (top, bottom): (i32, i32),
    ) -> RgbaImage {
        let mut covered = shot.clone();
        let step = 2160 / height;
        for (x, y, pixel) in covered.enumerate_pixels_mut() {
            let (x, y) = (x as i32 * step + 100, y as i32 * step + 200);
            if x >= left && (top..bottom).contains(&y) {
                let text = (y - top) % 48 >= 24 && (x - left) > 30 && (x - left) % 13 < 5;
                for channel in &mut pixel.0[..3] {
                    *channel = if text { 190 } else { *channel / 7 };
                }
            }
        }
        covered
    }

    #[test]
    fn a_row_is_what_it_was_while_the_games_tooltip_passes_over_it() {
        let book = read_table(DATA).unwrap();
        let game = game(1080, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        let page = |shot: &RgbaImage| capture(shot, game, place.page());
        // Their rows' runes end left of x 430 of the owner's screen, and the first ones start at
        // x 115, on paper from x 102 on.
        for (name, expected) in &SHOTS[1..] {
            let shot = shot(name);
            let (width, height) = (shot.width() / 2, shot.height() / 2);
            let shot = imageops::resize(&shot, width, height, FilterType::Triangle);
            let wanted: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
            let from_third = (expected[2].1, expected[5].1 + 20);
            let from_title = (200, expected[2].1 + 45);
            for (top, bottom) in [from_third, from_title] {
                let mut known = KnownRows::default();
                place.read_rows(&book, &page(&shot), &mut known);
                for left in [390, 220, 150, 100, 40, 270, 600] {
                    let at = format!("{name} covered from ({left}, {top})");
                    let covered = under_tooltip(&shot, game.height, left, (top, bottom));
                    let rows = place.read_rows(&book, &page(&covered), &mut known);
                    assert_eq!(names(&book, &rows), wanted, "{at}");
                    assert_eq!(rows.unknown, Vec::<String>::new(), "{at}");
                    for (row, (name, middle)) in rows.rows.iter().zip(*expected) {
                        // A row is found by the gaps around it too.
                        let touched = (top - 60..bottom + 60).contains(middle);
                        let under = (top + 40..bottom - 40).contains(middle);
                        let may_be: &[Seen] = if left == 600 || !touched {
                            &[Seen::Whole]
                        } else if left > 100 {
                            &[Seen::Whole, Seen::Start]
                        } else if under {
                            &[Seen::Nothing]
                        } else {
                            &[Seen::Whole, Seen::Start, Seen::Nothing]
                        };
                        assert!(may_be.contains(&row.seen), "{name} is {:?}: {at}", row.seen);
                    }
                }
            }
        }
    }

    #[test]
    fn a_book_is_open_while_it_shows_the_runes_of_a_row() {
        let book = read_table(DATA).unwrap();
        let game = game(2160, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        // A remnant with three combinations: the page is bare below.
        let (name, expected) = SHOTS[2];
        let mut short = shot(name);
        for (_, y, pixel) in short.enumerate_pixels_mut() {
            if y as i32 + 200 > expected[2].1 + 47 {
                pixel.0 = [80, 75, 62, 255];
            }
        }
        let mut known = KnownRows::default();
        let before = place.read_rows(&book, &capture(&short, game, place.page()), &mut known);
        assert!(known.shows_a_row());

        // The tooltip over its title and all of its rows from their second rune on.
        let covered = under_tooltip(&short, game.height, 190, (200, 2160));
        assert!(!place.sees_book(&book, &capture(&covered, game, place.sign(&book))));
        let rows = place.read_rows(&book, &capture(&covered, game, place.page()), &mut known);
        assert_eq!(names(&book, &rows), names(&book, &before));
        assert!(rows.rows.iter().all(|row| row.seen == Seen::Start));
        assert!(known.shows_a_row());

        // Closed: the game's world is there.
        let world = capture(&short, game, place.page()).len();
        for byte in [0, 25, 90, 160] {
            let mut known = KnownRows::default();
            place.read_rows(&book, &capture(&short, game, place.page()), &mut known);
            place.read_rows(&book, &vec![byte; world], &mut known);
            assert!(!known.shows_a_row(), "{byte}");
        }
    }

    #[test]
    fn a_row_the_table_lacks_is_not_taken_for_a_shorter_one() {
        // A patch before the table follows it: "Rune of Renown" starts as the "Lesser Mind Rune".
        let older: Vec<&str> = DATA
            .lines()
            .filter(|line| !line.contains("\tRune of Renown\t"))
            .collect();
        let older = older.join("\n");
        let book = read_table(&older).unwrap();
        let game = game(2160, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        let (name, expected) = SHOTS[1];
        let rows = read_anew(&place, &book, &capture(&shot(name), game, place.page()));
        let known = expected.iter().map(|(name, _)| *name);
        let wanted: Vec<&str> = known.filter(|name| *name != "Rune of Renown").collect();
        assert_eq!(names(&book, &rows), wanted);
        assert_eq!(rows.unknown, ["Arcane,Electrocuting,Fire,Life"]);
    }

    #[test]
    fn another_list_says_nothing_of_the_rows_before() {
        let book = read_table(DATA).unwrap();
        let game = game(2160, 0, 0);
        let place = BookPlace::in_game(game).unwrap();
        let page = |shot: &RgbaImage| capture(shot, game, place.page());
        let (first, expected) = (shot(SHOTS[1].0), SHOTS[1].1);
        let after_first = || {
            let mut known = KnownRows::default();
            place.read_rows(&book, &page(&first), &mut known);
            known
        };

        // As many rows in the same places: another tab, or the next remnant's book.
        let other = shot(SHOTS[2].0);
        let rows = place.read_rows(&book, &page(&other), &mut after_first());
        assert_eq!(rows, read_anew(&place, &book, &page(&other)));

        // The search box left three rows of them: the page is bare below.
        let mut fewer = first.clone();
        for (_, y, pixel) in fewer.enumerate_pixels_mut() {
            if y as i32 + 200 > expected[2].1 + 47 {
                pixel.0 = [80, 75, 62, 255];
            }
        }
        let rows = place.read_rows(&book, &page(&fewer), &mut after_first());
        let wanted: Vec<&str> = expected[..3].iter().map(|(name, _)| *name).collect();
        assert_eq!(names(&book, &rows), wanted);

        // Scrolled by half a row, with the tooltip over the runes of the rows from the third on.
        let (width, height) = first.dimensions();
        let mut slid = first.clone();
        let up = 48;
        let moved = imageops::crop_imm(&first, 0, 100 + up, width, height - 100 - up).to_image();
        imageops::replace(&mut slid, &moved, 0, 100);
        let covered = under_tooltip(&slid, game.height, 230, (expected[2].1 - 90, 2160));
        let rows = place.read_rows(&book, &page(&covered), &mut after_first());
        for (row, name) in rows.rows.iter().zip(names(&book, &rows)) {
            let slid = |(told, middle): &(&str, i32)| {
                *told == name && (row.middle - (middle - up as i32)).abs() <= 4
            };
            assert!(expected.iter().any(slid), "{name} at {}", row.middle);
        }
    }

    #[test]
    fn the_table_draws_every_rune_and_names_what_each_combination_gives() {
        let book = read_table(DATA).unwrap();
        assert_eq!(book.runes.len(), 33);
        let rewards = || book.combinations.iter().flat_map(|known| &known.rewards);
        assert_eq!(rewards().count(), 323);
        let of = |name: &str| rewards().find(|reward| reward.name == name).unwrap();
        assert_eq!(
            of("Armourer's Scrap").item,
            Some("Metadata/Items/Currency/CurrencyArmourQuality")
        );
        assert!(rewards().any(|reward| reward.name == "Chaos Orb" && reward.count == 10));
        assert_eq!(of("Unique Jewellery").item, None);
        // A gem is given with a level or without.
        let skyfalls = rewards().filter(|reward| reward.name == "Skyfall");
        let mut levels: Vec<Option<u32>> = skyfalls.map(|gem| gem.gem).collect();
        levels.sort_unstable();
        assert_eq!(levels, [Some(0), Some(20)]);
        assert_eq!(of("Chaos Orb").gem, None);
        // One set of runes for fourteen levels of flux, by the area's level.
        let flux = book
            .combinations
            .iter()
            .find(|known| known.rewards.len() > 2)
            .unwrap();
        assert_eq!(flux.rewards.len(), 14);
        let mut levels: Vec<(u32, u32)> = flux.rewards.iter().map(|flux| flux.levels).collect();
        levels.sort_unstable();
        assert!(levels.windows(2).all(|pair| pair[0].1 < pair[1].0));
    }

    #[test]
    fn a_malformed_table_is_refused_with_its_line() {
        let refused = |table: &str| read_table(table).err().unwrap();
        assert!(refused("").contains("no combinations"));
        let mut lines: Vec<&str> = DATA.lines().collect();
        let recipe = "recipe\tFire,Nothing\t1\t\tA Thing\t1\t100\t";
        lines.push(recipe);
        assert_eq!(
            refused(&lines.join("\n")),
            format!("line {}: runes the table doesn't draw", lines.len())
        );
        assert!(refused("rune\tFire\t00\t00").contains("line 1: a bad picture"));
        assert!(refused("page\t1\t2\t3").contains("line 1: 4 fields"));
        // Without its page the table can't tell an open book.
        assert_eq!(
            refused(&DATA.lines().skip(1).collect::<Vec<_>>().join("\n")),
            "no page"
        );
    }
}
