//! `ParsedItem` and everything it's built from -- the output shape of `item-parser`'s real
//! clipboard-text parser, and the input shape `stat-filters`/`trade-client` consume for the
//! Price Check feature. Field shapes are ported field-for-field from the real, working
//! reference's `ParsedItem` interface (`exiled-exchange-2/renderer/src/parser/ParsedItem.ts:42-135`,
//! cited exhaustively in `.tmp/research/ItemTextFormat.md` section 3) -- cited as the format's
//! ground truth (dictated by the PoE2 game client itself), never as code to copy.
//!
//! Two deliberate departures from the reference. No `info: BaseType` field: the reference
//! resolves a parsed name/base-type string against its own bundled local item database to get a
//! canonical `BaseType` record (icon, tags, craftable/unique/map/gem/armour info); this project
//! deliberately ships no local item database (every stat/item catalog is trade-API-sourced, see
//! the plan's Context section),
//! so `ParsedItem` keeps the raw parsed `name`/`base_type` strings directly instead, and
//! `category: Option<ItemCategory>` (resolved from `item-parser`'s own `Item Class:` table, not
//! a local database) stands in for classification. `statsByType: StatCalculated[]` (the
//! reference's pre-grouped/aggregated stat view) has no field here either: `stat-filters`'
//! `build_filters` computes the equivalent grouping on demand straight from `mods`, rather than
//! caching it on the parsed item -- nothing in this workspace needs it stored.
//!
//! Every other field of the reference interface is ported here even where this plan's own
//! `item-parser` steps have no parser function that populates it yet (`heist`, `trials`,
//! `logbook_area_mods`, `sentinel_charge`, `talisman_tier`, `area_level`, `base_percentile`) --
//! per the plan's own instruction, this interface is the exhaustive, verified reference for
//! everything PoE2's real clipboard text can structurally contain, not a list to trim down to
//! only what's parsed today. Fields with no populating parser simply stay at their `Default`
//! value (`None`/empty/`false`) after parsing; that is expected, not a bug, until a future plan
//! adds the parser for that item type. `ParsedItem` derives `Default` specifically so
//! `item-parser`'s ~15 independent, ordered section-parser functions can each mutate only the
//! 1-2 fields they own, matching the reference's own `parsers` array architecture
//! (`Parser.ts:132-187`).

use serde::{Deserialize, Serialize};

use crate::ItemCategory;

/// `ItemRarity` -- `ParsedItem.ts:6-11`. Currency/Gem/DivinationCard/Quest are not rarities in
/// the reference (they only ever set `category`); mirrored here by simply leaving `rarity: None`
/// for those categories rather than adding fake enum variants for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemRarity {
    Normal,
    Magic,
    Rare,
    Unique,
}

/// Where a stat/mod came from. `trade_key()` is the exact string used as the trade catalog's
/// per-mod-type namespace and as the search-request id prefix (verified live: `explicit.stat_*`,
/// `implicit.stat_*`, `fractured.stat_*`, `enchant.stat_*`, `rune.stat_*`, `desecrated.stat_*`,
/// `crafted.stat_*`, `pseudo.pseudo_*` -- confirmed via a real `curl` of
/// `/api/trade2/data/stats`; `sanctum`/`skill` confirmed via `dataParser`'s own `MOD_TYPES`
/// constant, `.tmp/research/StatIdMapping.md` section 3). `Augment`/`AddedAugment` (PoE2's
/// socket-rune system) both map to `"rune"`, not `"augment"` -- confirmed via
/// `exiled-exchange-2`'s `dataParser/src/services/nd_builder_service.py`'s `AUGMENT -> RUNE`
/// output-key special case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModifierType {
    Pseudo,
    Explicit,
    Implicit,
    Crafted,
    Enchant,
    Scourge,
    Necropolis,
    Veiled,
    Fractured,
    Augment,
    AddedAugment,
    Sanctum,
    Desecrated,
    Skill,
}

impl ModifierType {
    pub fn trade_key(&self) -> &'static str {
        match self {
            ModifierType::Pseudo => "pseudo",
            ModifierType::Explicit => "explicit",
            ModifierType::Implicit => "implicit",
            ModifierType::Crafted => "crafted",
            ModifierType::Enchant => "enchant",
            ModifierType::Scourge => "scourge",
            ModifierType::Necropolis => "necropolis",
            ModifierType::Veiled => "veiled",
            ModifierType::Fractured => "fractured",
            ModifierType::Augment | ModifierType::AddedAugment => "rune",
            ModifierType::Sanctum => "sanctum",
            ModifierType::Desecrated => "desecrated",
            ModifierType::Skill => "skill",
        }
    }
}

/// Which affix slot a mod occupies -- the bracket header's `Prefix Modifier`/`Suffix Modifier`
/// (`Префикс`/`Суффикс` on the Russian client), EE2's `ModifierInfo.generation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModGeneration {
    Prefix,
    Suffix,
}

/// Parsed from a bracketed `{ Prefix Modifier "Name" (Tier: N) — tag, tag }` line
/// (`advanced-mod-desc.ts:parseModInfoLine`) or inferred from a flat line's trailing
/// `" (rune)"`/`" (enchant)"`/etc. suffix (`advanced-mod-desc.ts:parseModType`) when no bracket
/// is present. `generation`/`name`/`tier`/`rank`/`tags`/`increased` are only ever populated by
/// the bracket form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModifierInfo {
    pub modifier_type: ModifierType,
    /// `None` for anything that isn't an explicit prefix/suffix (implicits, runes, enchants...).
    #[serde(default)]
    pub generation: Option<ModGeneration>,
    pub name: Option<String>,
    pub tier: Option<u32>,
    pub rank: Option<u32>,
    pub tags: Vec<String>,
    /// How much the game raises this modifier's values, in percent: the `— 53% Increased` its
    /// header ends with (`— 62% увеличение` on the Russian client), from an increased Effect of
    /// Suffixes, a catalyst's quality or the like. The copy prints the modifier's own roll; the
    /// item has the raised one, and so does the trade site (`ParsedStat::raised`).
    #[serde(default)]
    pub increased: Option<u32>,
}

/// One number of a modifier the game raises by `percent`, as the item has it and the trade site
/// lists it: raised and cut to the number's own precision -- the game truncates (live 2026-10-17:
/// with 49% increased Effect of Suffixes a `2` is listed at 2 and a `17` at 25; with 40% Caster
/// quality a `34` at 47, with 40% Attack quality `18` to `32` at 25 to 44). A number without
/// decimals stays whole; one with decimals keeps one, or two where it prints two.
pub fn raise(roll: f64, percent: u32) -> f64 {
    let scale = if roll.fract() == 0.0 {
        1.0
    } else if (roll * 10.0).fract().abs() < 1e-6 {
        10.0
    } else {
        100.0
    };
    // Whole units of the number's precision, raised and truncated in integers: `100 * 1.15` in
    // floating point is 114.99999999999999.
    let units = (roll * scale).round() as i64;
    (units * (100 + i64::from(percent)) / 100) as f64 / scale
}

/// One numeric stat line, after roll-placeholder resolution against a `StatCatalog` (step 4).
/// `stat_id` is `None` for a line that matched a known TYPE marker but no known stat text
/// (mirrors the reference's `unknownModifiers`, but scoped per-stat here rather than
/// item-level, since a mod block genuinely can mix resolved and unresolved lines).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedStat {
    pub stat_id: Option<String>,
    pub text: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub dp: bool,
    pub unscalable: bool,
    /// The item's own wording, numbers templated to `#`, when it words the stat the other way
    /// round from the catalog's `text` (`#% reduced Attribute Requirements` for `#% increased
    /// Attribute Requirements`): `value`, `min` and `max` are negated into the catalog's terms,
    /// and this is how the item says them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negated_text: Option<String>,
    /// The item's own wording, numbers templated to `#`, when it prints the stat another way than
    /// the catalog's `text` without counting it the other way round (`#% шанс наложения
    /// оцепенения при нанесении удара` for `Накладывает оцепенение при нанесении удара`): the
    /// roll is in the catalog's terms already, and this is how the item says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub printed_text: Option<String>,
    /// The roll as the item has it, where its modifier's header raises it
    /// (`ModifierInfo::increased`): each printed number raised as the game raises it ([`raise`])
    /// and averaged as `value` averages them, in the catalog's terms as `value` is. `None` where
    /// nothing raises it, or nothing can (an `Unscalable Value` line): `value` is the item's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised: Option<f64>,
}

impl ParsedStat {
    /// The roll as the item has it, which is what the trade site lists and searches: `raised`
    /// where the modifier's header raises it, else `value`. Tiers and roll ranges go by the
    /// printed `value`, `min` and `max`.
    pub fn item_value(&self) -> f64 {
        self.raised.unwrap_or(self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedModifier {
    pub info: ModifierInfo,
    pub stats: Vec<ParsedStat>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Requirements {
    pub level: u32,
    pub str: u32,
    pub dex: u32,
    pub int: u32,
}

/// Rune/soul-core sockets on gear (letter `S` in clipboard text). Distinct from `GemSockets`
/// (letter `G`, Meta/Skill Gem's own skill-gem sockets) -- confirmed two different concepts,
/// two different parsers in the reference (`Parser.ts:830` vs `Parser.ts:886`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct AugmentSockets {
    pub empty: u32,
    pub current: u32,
    pub normal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct GemSockets {
    pub number: u32,
    pub linked: Option<u32>,
    pub white: u32,
}

/// `ItemInfluence` -- `ParsedItem.ts:13-20`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Influence {
    Crusader,
    Elder,
    Hunter,
    Redeemer,
    Shaper,
    Warlord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ElementKind {
    Fire,
    Cold,
    Lightning,
    Chaos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BlightedKind {
    Blighted,
    BlightRavaged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct WaystoneProperties {
    pub tier: Option<u32>,
    pub pack_size: Option<i32>,
    pub item_rarity: Option<i32>,
    pub monster_rarity: Option<i32>,
    pub drop_chance: Option<i32>,
    pub revives: Option<i32>,
    pub magic_monsters: Option<i32>,
    pub rare_monsters: Option<i32>,
    pub gold: Option<i32>,
    pub effectiveness: Option<i32>,
    pub blighted: Option<BlightedKind>,
}

/// Heist Blueprint-only info -- `ParsedItem.ts`'s `heist?: { wingsRevealed?, target? }`. No
/// `item-parser` step in this plan populates this (no Heist Blueprint fixture exists to verify
/// against, per `.tmp/research/ItemTextFormat.md` section 8); kept for interface parity, stays
/// `None` until a future plan adds the parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HeistTarget {
    Enchants,
    Trinkets,
    Gems,
    Replicas,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct HeistInfo {
    pub wings_revealed: Option<u32>,
    pub target: Option<HeistTarget>,
}

/// An Inscribed Ultimatum's hint line: the word it prints under its trial count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UltimatumHint {
    Victorious,
    Cowardly,
    Deadly,
}

/// The trial lines an Inscribed Ultimatum or a Djinn Barya prints beside its area level --
/// `ParsedItem.ts`'s `trials?: { numberOfTrials?, ultimatumHint? }`, read by `item-parser`'s
/// `parse_area_level`. They mark a trial item, which is searched by its area level (EE2's
/// `createTrialsFilters`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct TrialsInfo {
    pub number_of_trials: Option<u32>,
    pub ultimatum_hint: Option<UltimatumHint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ParsedItem {
    pub rarity: Option<ItemRarity>,
    /// Resolved trade category: `id` = trade filter string (e.g. `"weapon.crossbow"`). `None`
    /// for a class the trade site has no category for (a quest item, a Wombgift).
    pub category: Option<ItemCategory>,
    /// The item's class as its copy names it, in the client's language: the text after
    /// `Item Class:` (`Stackable Currency`, «Начертанные Ультиматумы»). `None` only where the
    /// copy has no such line: a Meta Skill Gem's.
    pub item_class: Option<String>,
    pub name: String,
    pub base_type: Option<String>,
    pub item_level: Option<u32>,
    /// PoE1-legacy Talisman tier and Incursion/Logbook-style area level. No `item-parser` step
    /// in this plan parses either (no confirmed live PoE2 marker for Talismans; area level is
    /// only relevant to the also-unparsed `logbook_area_mods`); kept for interface parity.
    pub talisman_tier: Option<u32>,
    pub area_level: Option<u32>,
    pub armour: Option<u32>,
    pub evasion: Option<u32>,
    pub energy_shield: Option<u32>,
    pub runic_ward: Option<u32>,
    pub block_chance: Option<u32>,
    /// UI-only in the reference (`calc-base.ts`'s `calcBasePercentile`): where this item's base
    /// AR/EV/ES roll sits within its base type's possible range. Requires a local base-item
    /// roll-range table this architecture deliberately doesn't ship (see the plan's Context
    /// section); always `None` here.
    pub base_percentile: Option<f64>,
    pub weapon_crit: Option<f64>,
    pub weapon_aps: Option<f64>,
    pub weapon_reload_time: Option<f64>,
    pub weapon_physical: Option<(u32, u32)>,
    pub weapon_elemental: Vec<(ElementKind, u32, u32)>,
    pub spirit: Option<u32>,
    pub quality: Option<u32>,
    pub quality_type: Option<String>,
    pub sockets: Option<AugmentSockets>,
    pub gem_sockets: Option<GemSockets>,
    pub gem_level: Option<u32>,
    pub waystone: Option<WaystoneProperties>,
    pub stack_size: Option<(u32, u32)>,
    pub is_unidentified: bool,
    pub unidentified_tier: Option<u32>,
    pub is_corrupted: bool,
    pub is_mirrored: bool,
    pub is_fractured: bool,
    pub is_synthesised: bool,
    pub is_veiled: bool,
    pub is_unmodifiable: bool,
    pub is_sanctified: bool,
    /// A unique's Vaal Cultivation: `Some(true)` when a modifier's header is `Vaal Unique
    /// Modifier` (the trade site's "mutated"), `Some(false)` when its modifiers carry headers but
    /// none of those, `None` for a text without modifier headers, which can't tell.
    #[serde(default)]
    pub mutated: Option<bool>,
    /// PoE2-specific alternate-art unique variant (`ParsedItem.ts`'s `isFoil?`).
    pub is_foil: bool,
    pub influences: Vec<Influence>,
    /// Expedition Logbook per-area mod lists (`ParsedItem.ts`'s `logbookAreaMods?`). No parser
    /// in this plan populates this; stays empty.
    pub logbook_area_mods: Vec<Vec<ParsedModifier>>,
    /// Sentinel item charge count. No parser in this plan populates this; stays `None`.
    pub sentinel_charge: Option<u32>,
    pub requirements: Option<Requirements>,
    pub mods: Vec<ParsedModifier>,
    /// Lines that matched a mod-type marker but resolved zero known stats at all (every
    /// `ParsedStat.stat_id` in that block is `None`) -- kept so the UI can show "N unrecognized
    /// modifiers" without failing the whole parse.
    pub unknown_mods: Vec<(String, ModifierType)>,
    pub heist: Option<HeistInfo>,
    pub trials: Option<TrialsInfo>,
    pub note: Option<String>,
    pub raw_text: String,
}

/// One trade-API stat entry, verbatim from `GET /api/trade2/data/stats` (verified live:
/// `{"id":"explicit.stat_4080418644","text":"# to Strength","type":"explicit"}`). `id` is used
/// directly, unmodified, as a search-request filter id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeStat {
    pub id: String,
    pub text: String,
    pub mod_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StatCatalog {
    pub stats: Vec<TradeStat>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raised_number_is_cut_as_the_trade_site_lists_it() {
        // Live listings, 2026-10-17: jewels with 49% and 50% increased Effect of Suffixes, and
        // rings with 40% Caster and Attack quality, whose rounding up would read higher.
        assert_eq!(raise(2.0, 49), 2.0, "2.98 listed at 2");
        assert_eq!(raise(17.0, 49), 25.0, "25.33 listed at 25");
        assert_eq!(raise(1.0, 50), 1.0, "1.5 listed at 1");
        assert_eq!(raise(34.0, 40), 47.0, "47.6 listed at 47");
        assert_eq!((raise(18.0, 40), raise(32.0, 40)), (25.0, 44.0));
        // Player report #13's jewel, 53%.
        let jewel = [19.0, 20.0, 15.0].map(|roll| raise(roll, 53));
        assert_eq!(jewel, [29.0, 30.0, 22.0]);
        // Exact in integers, where floating point is not: 100 * 1.15 = 114.99999999999999.
        assert_eq!(raise(100.0, 15), 115.0);
        // A decimal number keeps its precision.
        assert_eq!(raise(9.71, 53), 14.85);
        assert_eq!(raise(2.5, 53), 3.8);
        // A negative one is cut toward zero, as a positive one.
        assert_eq!(raise(-19.0, 53), -29.0);
        assert_eq!(raise(2.5, 0), 2.5);
    }
}
