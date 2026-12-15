//! Resolves a mod's suffix-stripped stat lines against a `poe2_domain::StatCatalog` -- the Rust
//! equivalent of `stat-translations.ts`'s `linesToStatStrings` + `tryParseTranslation`
//! (`.tmp/research/ItemTextFormat.md` section 5, `.tmp/research/StatIdMapping.md`) for a
//! trade-API-only catalog.
//!
//! The trade catalog carries ONE text per stat, while the client prints a stat in several ways;
//! EE2 keeps every printed variant as its own matcher in its `stats.ndjson`. Run against the live
//! EN catalog (`GET /api/trade2/data/stats`, 2026-09-22), the EE2 fixture suite missed on exactly
//! these differences, each bridged here:
//!
//! - a stat printed over two lines is one catalog text joined by a line break (a tablet's
//!   `Adds a Mirror of Delirium to a Map \n# use remaining`, with or without a space before the
//!   break): consecutive lines are tried joined, shortest span first, as `linesToStatStrings`
//!   does;
//! - a negative roll flips a word (`48% reduced Duration of Bleeding on You` is the catalog's
//!   `#% increased ...` at -48): `ClientStrings::negations` holds the word pairs, the value is
//!   negated;
//! - the catalog prints grammatical number for one value (`Has # Charm Slot`, `# use remaining`,
//!   `Loads an additional bolt`) where the item prints another (`Has 2 Charm Slots`, `17 uses
//!   remaining`, `Loads 2 additional bolts`): words may differ in their ending, and a
//!   `ClientStrings::number_words` word ("an") may stand for `#` (value 1);
//! - a weapon's accuracy and attack speed and an armour piece's defences and block are the
//!   `(Local)` catalog stats, which print exactly like their global counterparts, and a charm's
//!   duration and a jewel's mana on kill are the `(Charm)` and `(Jewel)` ones (`ITEM_FORMS`).
//! - a catalog text may print a number's sign (`+# к уровню всех умений Вихрь стрел`), which a
//!   templated line never keeps (`roll.rs` templates `+1` to `#`): texts are indexed unsigned;
//! - past all of these, EE2's own printed forms (`stat_forms`, from its `stats.ndjson`): a
//!   negative roll in words no pair covers, a 100% chance printed as a plain effect, a count of
//!   one as a word;
//! - an option stat -- the catalog lists each of its options as a stat of its own, `id|option`
//!   -- prints after its option the range of the options it can have, as a roll prints its range:
//!   a Mageblood's `Legacy of Diamond(Amethyst-Topaz)` is the catalog's `Legacy of Diamond`
//!   (`explicit.stat_264262054|4`).
//!
//! A catalog entry's mod type is its id's prefix -- the namespace `ModifierType::trade_key()`
//! names -- not its `type` field: rune stats are `rune.stat_*` ids typed `"augment"`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::OnceLock;

use poe2_domain::{ModifierType, ParsedStat, StatCatalog, TradeStat, raise};

use crate::client_strings::ClientStrings;
use crate::roll::{NumericRun, find_numeric_runs, template_candidates};

/// A trade site's stat catalog, indexed for matching printed stat lines: build it when the
/// catalog is loaded and parse every item against it. `parse_clipboard` used to index the
/// catalog for each item it parsed, which was nearly all of a parse's time (0.80 ms of 0.85,
/// measured 2026-09-24 over the 110 fixture items). Derefs to the catalog it holds.
pub struct IndexedCatalog {
    catalog: StatCatalog,
    /// Single-line texts by mod type, then text (`unsigned`): their stats' positions in
    /// `catalog.stats`.
    single_line: HashMap<String, HashMap<String, usize>>,
    /// Multi-line texts by mod type, then text without the spaces around its line breaks
    /// (`unsigned`).
    multi_line: HashMap<String, HashMap<String, usize>>,
    /// The most lines any catalog text spans.
    max_lines: usize,
    /// Every stat by mod type, then word count, for the grammatical-number fallback; built by
    /// the first line that falls through to it, which most items never have.
    by_word_count: OnceLock<HashMap<String, HashMap<usize, Vec<usize>>>>,
}

/// A catalog entry's mod type: its id's `rune`/`explicit`/... prefix.
fn mod_type_of(stat: &TradeStat) -> &str {
    stat.id.split_once('.').map_or("", |(mod_type, _)| mod_type)
}

/// `text` with the whitespace around each line break dropped: the live catalog writes both
/// `"Map \n# use"` and `"found\nYour"`, and joined clipboard lines have none.
pub(crate) fn without_break_spaces(text: &str) -> String {
    text.split('\n')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` without the sign before its `#`s: a templated line has none (`roll.rs`), while 269 of the
/// live RU catalog's texts print one (`+# к уровню всех умений Вихрь стрел`, 2026-09-23).
fn unsigned(text: &str) -> Cow<'_, str> {
    if text.contains("+#") {
        Cow::Owned(text.replace("+#", "#"))
    } else {
        Cow::Borrowed(text)
    }
}

/// `text`'s words, each line break a word of its own, so line structure takes part in
/// comparisons.
fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            words.push("\n");
        }
        words.extend(line.split(' ').filter(|word| !word.is_empty()));
    }
    words
}

impl IndexedCatalog {
    pub fn new(catalog: StatCatalog) -> Self {
        let mut single_line: HashMap<String, HashMap<String, usize>> = HashMap::new();
        let mut multi_line: HashMap<String, HashMap<String, usize>> = HashMap::new();
        let mut max_lines = 1;
        for (position, stat) in catalog.stats.iter().enumerate() {
            let mod_type = mod_type_of(stat);
            if stat.text.contains('\n') {
                max_lines = max_lines.max(stat.text.split('\n').count());
                multi_line.entry(mod_type.to_owned()).or_default().insert(
                    unsigned(&without_break_spaces(&stat.text)).into_owned(),
                    position,
                );
            } else {
                let texts = single_line.entry(mod_type.to_owned()).or_default();
                let text = unsigned(&stat.text).into_owned();
                // A text that is both a stat's own and another stat's option (`Blood Magic`, a
                // keystone and an option of `#(Ancestral Bond-Zealot's Oath)` in the live EN
                // catalog, 2026-09-23) means the stat itself, as EE2 reads it.
                let option_over_stat = stat.id.contains('|')
                    && texts
                        .get(&text)
                        .is_some_and(|&kept| !catalog.stats[kept].id.contains('|'));
                if !option_over_stat {
                    texts.insert(text, position);
                }
            }
        }
        Self {
            catalog,
            single_line,
            multi_line,
            max_lines,
            by_word_count: OnceLock::new(),
        }
    }

    /// The stat printed exactly as `text` (line-break spacing aside) under `mod_type`.
    fn exact(&self, mod_type: &str, text: &str) -> Option<&TradeStat> {
        let position = if text.contains('\n') {
            *self
                .multi_line
                .get(mod_type)?
                .get(without_break_spaces(text).as_str())?
        } else {
            *self.single_line.get(mod_type)?.get(text)?
        };
        Some(&self.catalog.stats[position])
    }

    fn by_word_count(&self) -> &HashMap<String, HashMap<usize, Vec<usize>>> {
        self.by_word_count.get_or_init(|| {
            let mut buckets: HashMap<String, HashMap<usize, Vec<usize>>> = HashMap::new();
            for (position, stat) in self.catalog.stats.iter().enumerate() {
                buckets
                    .entry(mod_type_of(stat).to_owned())
                    .or_default()
                    .entry(words(&stat.text).len())
                    .or_default()
                    .push(position);
            }
            buckets
        })
    }

    /// The one stat under `mod_type` that `text` prints in another grammatical number, and the
    /// value its number words imply (`Some(1.0)` when `text` has `an` where the catalog has `#`).
    /// `None` when no stat or several different ones fit.
    fn by_grammatical_number(
        &self,
        mod_type: &str,
        text: &str,
        cs: &ClientStrings,
    ) -> Option<(&TradeStat, Option<f64>)> {
        let text_words = words(text);
        let bucket = self.by_word_count().get(mod_type)?.get(&text_words.len())?;
        let mut found: Option<(&TradeStat, Option<f64>)> = None;
        for &position in bucket {
            let stat = &self.catalog.stats[position];
            let Some(implied) = same_but_number(&text_words, &words(&stat.text), cs) else {
                continue;
            };
            match found {
                Some((other, _)) if other.id != stat.id => return None,
                Some(_) => {}
                None => found = Some((stat, implied)),
            }
        }
        found
    }

    fn by_id(&self, id: &str) -> Option<&TradeStat> {
        self.catalog.stats.iter().find(|stat| stat.id == id)
    }
}

impl Deref for IndexedCatalog {
    type Target = StatCatalog;

    fn deref(&self) -> &StatCatalog {
        &self.catalog
    }
}

impl Default for IndexedCatalog {
    fn default() -> Self {
        Self::new(StatCatalog::default())
    }
}

/// Whether `printed` and `catalog` are one text in different grammatical number: word for word
/// equal, save words differing only in a short ending (`Slots`/`Slot`, `ячейки`/`ячейку`) and a
/// number word facing `#`. Returns the value such a number word implies, if one stands in for
/// the catalog's `#`.
fn same_but_number(printed: &[&str], catalog: &[&str], cs: &ClientStrings) -> Option<Option<f64>> {
    let number_word = |word: &str| cs.number_words.contains(&word);
    let mut implied = None;
    for (&p, &c) in printed.iter().zip(catalog) {
        if p == c || (p == "#" && number_word(c)) || same_stem(p, c) {
            continue;
        }
        if c == "#" && number_word(p) {
            implied = Some(1.0);
            continue;
        }
        return None;
    }
    Some(implied)
}

/// Two words sharing a stem of at least three characters and at least half the longer word,
/// each ending past it in at most three characters.
fn same_stem(a: &str, b: &str) -> bool {
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let (a_len, b_len) = (a.chars().count(), b.chars().count());
    common >= 3 && common * 2 >= a_len.max(b_len) && a_len - common <= 3 && b_len - common <= 3
}

/// `text` with its first whole word `from` replaced by `to`; `None` when `text` has no such
/// word.
fn replace_word(text: &str, from: &str, to: &str) -> Option<String> {
    let mut offset = 0;
    for word in text.split([' ', '\n']) {
        if word == from {
            let mut replaced = String::with_capacity(text.len() + to.len());
            replaced.push_str(&text[..offset]);
            replaced.push_str(to);
            replaced.push_str(&text[offset + word.len()..]);
            return Some(replaced);
        }
        offset += word.len() + 1;
    }
    None
}

/// Which items carry a stat in its own form.
#[derive(Clone, Copy)]
enum FormOn {
    Weapons,
    /// Armour pieces: every `armour.*` category but quivers, which hold no defences of their own.
    Armour,
    /// Life and mana flasks: every `flask.*` category but charms.
    Flasks,
    Charms,
    Jewels,
}

impl FormOn {
    fn applies(self, category: &str) -> bool {
        match self {
            FormOn::Weapons => category.starts_with("weapon."),
            FormOn::Armour => category.starts_with("armour.") && category != "armour.quiver",
            FormOn::Flasks => category.starts_with("flask.") && category != "flask.charm",
            FormOn::Charms => category == "flask.charm",
            FormOn::Jewels => category == "jewel" || category.starts_with("jewel."),
        }
    }
}

/// `(stat's hash, its form's hash, the items that carry the form)`: every catalog stat the trade
/// site files under another id on some kinds of item, whose text is the other's plus the kind in
/// brackets. EE2 names both ids for these stats (`stats.ndjson`); the item's own kind decides.
/// - `(Local)`/`(На предмете)`: a weapon's accuracy and attack speed, an armour piece's defences
///   and block (live catalog, 2026-09-22).
/// - `(Charm)` and `(Flask)`: `#% increased Duration`, which no catalog text prints as it is, so
///   it comes from EE2's printed form (`stat_forms`), the flask's stat first. Report #9
///   (2026-10-11): a unique charm was searched by the flask's stat, which no charm listing
///   carries, and its exact search found nothing.
/// - `(Jewel)`: `Recover #% of maximum Mana on Kill`, which jewel listings carry only in that form
///   (2026-10-11: 0 jewels with the general stat, over 10000 with the jewel's).
const ITEM_FORMS: [(&str, &str, FormOn); 11] = [
    // # to Accuracy Rating
    ("stat_803737631", "stat_691932474", FormOn::Weapons),
    // #% increased Attack Speed
    ("stat_681332047", "stat_210067635", FormOn::Weapons),
    // # to maximum Energy Shield
    ("stat_3489782002", "stat_4052037485", FormOn::Armour),
    // # to Evasion Rating
    ("stat_2144192055", "stat_53045048", FormOn::Armour),
    // # to Armour
    ("stat_809229260", "stat_3484657501", FormOn::Armour),
    // #% increased Evasion Rating
    ("stat_2106365538", "stat_124859000", FormOn::Armour),
    // #% increased Armour
    ("stat_2866361420", "stat_1062208444", FormOn::Armour),
    // #% increased Block chance
    ("stat_4147897060", "stat_2481353198", FormOn::Armour),
    // #% increased Duration: the flask's form, then the charm's
    ("stat_1256719186", "stat_2541588185", FormOn::Charms),
    ("stat_2541588185", "stat_1256719186", FormOn::Flasks),
    // Recover #% of maximum Mana on Kill
    ("stat_1030153674", "stat_1604736568", FormOn::Jewels),
];

/// `stat`, or its form for `category`'s kind of item (`ITEM_FORMS`).
fn item_form<'a>(
    stat: &'a TradeStat,
    category: Option<&str>,
    index: &'a IndexedCatalog,
) -> &'a TradeStat {
    let Some(category) = category else {
        return stat;
    };
    let Some((mod_type, hash)) = stat.id.split_once('.') else {
        return stat;
    };
    ITEM_FORMS
        .iter()
        .find(|&&(from, _, on)| from == hash && on.applies(category))
        .and_then(|&(_, form, _)| index.by_id(&format!("{mod_type}.{form}")))
        .unwrap_or(stat)
}

/// How one printed text resolved.
struct Resolved<'a> {
    stat: &'a TradeStat,
    /// The catalog stat counts the other way (`reduced` for `increased`): the roll is negated,
    /// and this is the printed text that says so.
    negated: Option<String>,
    /// A number word stood in for the catalog's `#`, with this value.
    implied: Option<f64>,
    /// An EE2 printed form (`stat_forms`) gave the stat, worded another way than the catalog's
    /// text but not the other way round: how the item says it.
    printed: Option<String>,
}

/// Resolves one printed text, numbers already templated to `#`: exactly, then with a word of a
/// `negations` pair flipped, then in another grammatical number.
fn resolve_text<'a>(
    text: &str,
    mod_type: &str,
    cs: &ClientStrings,
    index: &'a IndexedCatalog,
) -> Option<Resolved<'a>> {
    if let Some(stat) = index.exact(mod_type, text) {
        return Some(Resolved {
            stat,
            negated: None,
            implied: None,
            printed: None,
        });
    }
    for &(positive, negative) in cs.negations {
        for (from, to) in [(negative, positive), (positive, negative)] {
            if let Some(flipped) = replace_word(text, from, to)
                && let Some(stat) = index.exact(mod_type, &flipped)
            {
                return Some(Resolved {
                    stat,
                    negated: Some(text.to_owned()),
                    implied: None,
                    printed: None,
                });
            }
        }
    }
    index
        .by_grammatical_number(mod_type, text, cs)
        .map(|(stat, implied)| Resolved {
            stat,
            negated: None,
            implied,
            printed: None,
        })
        .or_else(|| by_printed_form(text, mod_type, cs, index))
}

/// The stat EE2 knows `text` as a printed form of (`stat_forms`), under `mod_type`: the first of
/// its trade ids the catalog lists for that mod type.
fn by_printed_form<'a>(
    text: &str,
    mod_type: &str,
    cs: &ClientStrings,
    index: &'a IndexedCatalog,
) -> Option<Resolved<'a>> {
    let forms = if text.contains('\n') {
        cs.stat_forms.get(&without_break_spaces(text))
    } else {
        cs.stat_forms.get(text)
    }?;
    forms.iter().find_map(|form| {
        let stat = form
            .ids
            .iter()
            .filter(|id| id.split_once('.').is_some_and(|(kind, _)| kind == mod_type))
            .find_map(|id| index.by_id(id))?;
        Some(Resolved {
            stat,
            negated: form.negated.then(|| text.to_owned()),
            implied: form.value,
            printed: (!form.negated).then(|| text.to_owned()),
        })
    })
}

/// Whether `line` opens a parenthesised reminder text (EE2's `LOCALIZED_PAREN_LEFT`).
fn opens_reminder(line: &str) -> bool {
    line.trim_start().starts_with(['(', '（'])
}

/// Whether `line` closes a parenthesised reminder text (EE2's `LOCALIZED_PAREN_RIGHT`).
fn closes_reminder(line: &str) -> bool {
    line.trim_end().ends_with([')', '）'])
}

/// Resolves one mod's suffix-stripped stat `lines` (e.g. `["173(170-179)% increased Physical
/// Damage"]`) against the catalog for `modifier_type`, into one `ParsedStat` per stat: a stat
/// printed over several lines becomes one, parenthesised reminder text none. A line nothing in
/// the catalog matches still becomes a stat, with `stat_id: None`. `increased` is how much the
/// modifier's header says the game raises its values (`ParsedStat::raised`). `category` is the
/// item's trade category, which picks the form of a stat the trade site files by kind of item
/// (`ITEM_FORMS`).
pub fn resolve_stat_lines(
    lines: &[&str],
    modifier_type: ModifierType,
    increased: Option<u32>,
    category: Option<&str>,
    cs: &ClientStrings,
    index: &IndexedCatalog,
) -> Vec<ParsedStat> {
    let mut stats = Vec::new();
    let mut start = 0;
    let mut in_reminder = false;
    while start < lines.len() {
        let line = lines[start];
        if !in_reminder && opens_reminder(line) {
            in_reminder = true;
        }
        if in_reminder {
            in_reminder = !closes_reminder(line);
            start += 1;
            continue;
        }
        // Shortest span first, as `linesToStatStrings` tries them: a line joins the next ones
        // only when it resolves on no catalog stat by itself.
        let longest = (lines.len() - start).min(index.max_lines);
        let resolved = (1..=longest).find_map(|span| {
            resolve_span(
                &lines[start..start + span],
                modifier_type,
                increased,
                category,
                cs,
                index,
            )
            .map(|stat| (stat, span))
        });
        match resolved {
            Some((stat, span)) => {
                stats.push(stat);
                start += span;
            }
            None => {
                stats.push(unresolved(line, cs));
                start += 1;
            }
        }
    }
    stats
}

/// The catalog stat `lines` print, joined by line breaks, if the catalog has one.
fn resolve_span(
    lines: &[&str],
    modifier_type: ModifierType,
    increased: Option<u32>,
    category: Option<&str>,
    cs: &ClientStrings,
    index: &IndexedCatalog,
) -> Option<ParsedStat> {
    // The client prints `()` where a stat lacks an advanced description (a Megalomaniac's
    // `Allocates Incendiary()`), which EE2's `_statPlaceholderGenerator` drops before matching,
    // and `(...)` where it leaves one out (Pale Sovereign's Demand's `Grants Lesser Menace
    // Affinity(...)`, Path of Exile 2 1.0), which no text of the live catalogs has (2026-12-13).
    let mut joined = lines.join("\n");
    for placeholder in ["()", "(...)"] {
        if joined.contains(placeholder) {
            joined = joined.replace(placeholder, "");
        }
    }
    let resolve = |joined: &str| {
        let (text, unscalable) = match joined.strip_suffix(cs.unscalable_value) {
            Some(rest) => (rest, true),
            None => (joined, false),
        };
        let mut runs = find_numeric_runs(text);
        let mod_type = modifier_type.trade_key();
        let candidates = template_candidates(text, &runs);
        let (resolved, literal) = candidates.iter().find_map(|(candidate, literal)| {
            Some((resolve_text(candidate, mod_type, cs, index)?, *literal))
        })?;
        // A number the catalog's text has baked in is no roll: `1% increased Spirit Reservation
        // Efficiency of Buff Skills per 100 Maximum Life` rolls at 1, not at 1 and 100's mean
        // (player report #19), and `Defend with 200% of Armour` is a flag.
        let mut position = 0;
        runs.retain(|_| {
            let rolls = literal & (1 << position) == 0;
            position += 1;
            rolls
        });
        Some(stat_from(
            &resolved, category, &runs, unscalable, increased, index,
        ))
    };
    // An option stat's advanced description is the range of its options, after the option the
    // item has: a Mageblood's `Legacy of Diamond(Amethyst-Topaz)`, the catalog's `Legacy of
    // Diamond` (player report #12, 2026-10-13). Dropped only from a line that matches nothing as
    // printed: a Russian catalog text can hold a letter's bracket of its own (`секунд(-ы)`).
    resolve(&joined).or_else(
        || match option_range_regex().replace_all(&joined, "$option") {
            Cow::Owned(bare) => resolve(&bare),
            Cow::Borrowed(_) => None,
        },
    )
}

/// An option's range of options, right after the option's last letter: `(Amethyst-Topaz)`, two
/// names without a digit or a bracket, the first one not opening with the hyphen of a Russian
/// plural's ending (`(-ы)`).
fn option_range_regex() -> &'static regex::Regex {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?P<option>\p{L})\([^()\d\-][^()\d]*-[^()\d]+\)")
            .expect("option range regex")
    });
    &RE
}

/// An unresolved line's stat.
fn unresolved(line: &str, cs: &ClientStrings) -> ParsedStat {
    let (text, unscalable) = match line.strip_suffix(cs.unscalable_value) {
        Some(rest) => (rest, true),
        None => (line, false),
    };
    let runs = find_numeric_runs(text);
    ParsedStat {
        unscalable: unscalable || runs.is_empty(),
        ..rolled(None, text.to_string(), &runs)
    }
}

/// The stat `resolved` names, rolled at `runs`: the numbers its catalog text has a `#` for.
fn stat_from<'a>(
    resolved: &Resolved<'a>,
    category: Option<&str>,
    runs: &[NumericRun],
    unscalable: bool,
    increased: Option<u32>,
    index: &'a IndexedCatalog,
) -> ParsedStat {
    let stat = item_form(resolved.stat, category, index);
    let mut parsed = rolled(Some(stat.id.clone()), stat.text.clone(), runs);
    if let Some(value) = resolved.implied.filter(|_| runs.is_empty()) {
        parsed.value = value;
        parsed.min = value;
        parsed.max = value;
    }
    if let Some(printed) = &resolved.negated {
        (parsed.value, parsed.min, parsed.max) = (-parsed.value, -parsed.max, -parsed.min);
        parsed.negated_text = Some(printed.clone());
    }
    parsed.printed_text = resolved.printed.clone();
    parsed.unscalable = unscalable || (runs.is_empty() && resolved.implied.is_none());
    // As the item has it, where the header raises the modifier: each printed number raised as the
    // trade site lists it, then averaged as `value` is -- not the average raised, which overshoots
    // a stat of two numbers (`18` to `32` at 40% is listed 25 to 44, 34.5, not 35).
    parsed.raised = increased
        .filter(|&percent| percent > 0 && !parsed.unscalable)
        .map(|percent| {
            let numbers = rolled_runs(runs);
            let raised = if numbers.is_empty() {
                // An implied number (`an additional Arrow`), the only one there is.
                raise(resolved.implied.unwrap_or(0.0), percent)
            } else {
                numbers
                    .iter()
                    .map(|run| raise(run.value, percent))
                    .sum::<f64>()
                    / numbers.len() as f64
            };
            if resolved.negated.is_some() {
                -raised
            } else {
                raised
            }
        });
    parsed
}

/// The numbers a stat rolls at, as [`rolled`] averages them: two or four at their mean, anything
/// else at the first.
fn rolled_runs(runs: &[NumericRun]) -> &[NumericRun] {
    match runs.len() {
        0 => &[],
        2 | 4 => runs,
        _ => &runs[..1],
    }
}

/// A stat rolled from `runs`: several numbers on one stat are still one stat ("Adds 12(10-15) to
/// 220(200-240) Lightning Damage" is `Adds # to # Lightning Damage`), and the trade API filters it
/// by their average -- EE2's `getRollOrMinmaxAvg` (`stat-translations.ts`) rolls two or four
/// numbers at their mean and anything else at the first. Summing them instead (one stat per
/// number, grouped downstream) doubled every such filter's bounds and emptied its searches. No
/// runs at all is a flag stat (an `" — Unscalable Value"` line, a named allocation, a stat whose
/// catalog text has no `#`), rolled at 0.
fn rolled(stat_id: Option<String>, text: String, runs: &[NumericRun]) -> ParsedStat {
    let rolled = rolled_runs(runs);
    // `sum` of no `f64`s is -0.0; a flag stat rolls at a plain 0.
    let mean = |field: fn(&NumericRun) -> f64| {
        rolled.iter().map(field).fold(0.0, |sum, value| sum + value) / rolled.len().max(1) as f64
    };
    ParsedStat {
        stat_id,
        text,
        value: mean(|run| run.value),
        min: mean(|run| run.min),
        max: mean(|run| run.max),
        dp: rolled.iter().any(|run| run.dp),
        unscalable: false,
        negated_text: None,
        printed_text: None,
        raised: None,
    }
}
