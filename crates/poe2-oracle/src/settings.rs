//! The player's settings. The settings window (`ui::settings_view`) changes them a control at a
//! time, each change saved and applied at once; the rest of the app reads them at startup and after
//! every change.
//!
//! Stored as JSON in `paths::settings_file` -- `%APPDATA%\poe2-oracle\config\settings.json` on
//! Windows (directories 5.0.1's `win.rs` joins the roaming app-data folder, the project path and
//! `config`). Loading never fails: no file means
//! defaults, and a file that can't be read or parsed is set aside as `settings.json.bak` -- kept
//! for the player, out of the next save's way -- in favour of defaults. Fields the file lacks take
//! their defaults, fields this version doesn't know are ignored, and a choice this version doesn't
//! know (a newer version's, read back after a downgrade) falls back to its default alone instead
//! of costing the whole file.
//!
//! The installer's privacy page can leave the player's choices of «Обновлять автоматически» and
//! «Отправлять анонимную статистику» for the next start (`apply_installer_choices`).
//!
//! Plain data and file I/O, no Windows API: it builds and is tested on every target.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use item_parser::ItemLanguage;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use trade_client::ListingStatus;

use crate::overlay_layout::PanelPositions;
use crate::paths;

/// The file layout [`Settings`] reads and writes. A change to what an existing field means bumps
/// it, and [`load`] converts older files before handing them out. 2: new checks search instant
/// buyouts by default, and a version-1 file's old default moves there. 3: the price panel's places
/// are kept from the inventory and the stash, no longer from the game's left edge, and a version-2
/// file's places are dropped. 4: `statistics` joins the file, and a version-3 file takes the value
/// of its `check_updates`.
pub const SETTINGS_VERSION: u32 = 4;

/// The smallest [`Settings::ui_scale`].
pub const MIN_UI_SCALE: f32 = 0.8;
/// The largest [`Settings::ui_scale`].
pub const MAX_UI_SCALE: f32 = 1.5;
/// The averaging windows the XP rate offers, in minutes: the half-life of its weighting.
pub const XP_RATE_WINDOWS: [u16; 4] = [5, 10, 20, 30];
/// How often the account's private leagues may be looked up again by themselves, in minutes
/// ([`Settings::private_leagues_refresh_minutes`]); `0` is never.
pub const PRIVATE_LEAGUE_REFRESHES: [u16; 3] = [15, 60, 360];
/// The most saved regular expressions the settings keep ([`Settings::regexes`]).
pub const MAX_REGEXES: usize = 64;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    /// The layout the file was written in; always [`SETTINGS_VERSION`] once loaded.
    pub version: u32,
    /// Which league searches run in.
    #[serde(deserialize_with = "or_default")]
    pub league: LeagueChoice,
    /// The game client's language: the language copied items arrive in.
    #[serde(deserialize_with = "or_default")]
    pub client_language: ClientLanguage,
    /// The language of the app's own words (`crate::i18n`).
    #[serde(deserialize_with = "or_default")]
    pub interface_language: InterfaceLanguage,
    /// Start with Windows. The registry is the truth here -- the installer and Task Manager change
    /// it too -- so read `platform::autostart::autostart_enabled` into this before showing it.
    pub autostart: bool,
    /// Where the running app shows itself: its notification-area icon, a taskbar button, or both.
    #[serde(deserialize_with = "or_default")]
    pub app_icon: AppIcon,
    /// The global price-check hotkey; passes [`Hotkey::check`] once loaded.
    #[serde(deserialize_with = "or_default")]
    pub hotkey: Hotkey,
    /// The sellers a new price check searches; the panel's chip still switches them per item.
    #[serde(deserialize_with = "or_default")]
    pub listing_status: ListingStatusChoice,
    /// The seller column of the results table.
    pub show_seller_column: bool,
    /// A click in the game outside the price panel closes it, as Esc does; the click still reaches
    /// the game. Off -- the default -- leaves Esc and the panel's × as the only ways to close it in
    /// the game; going to another program closes it either way.
    pub close_on_click_outside: bool,
    /// While a remnant's book of rune combinations is open, plates beside its rows say what each
    /// reward sells for on the Currency Exchange.
    pub remnant_prices: bool,
    /// Overlay size factor, [`MIN_UI_SCALE`] to [`MAX_UI_SCALE`].
    pub ui_scale: f32,
    /// The experience-rate / level-ETA overlay.
    pub xp_overlay: bool,
    /// The overlay also shows how much of the level is earned.
    pub xp_show_percent: bool,
    /// The overlay also shows the current map's time, what it earned and the session's average
    /// map time.
    pub xp_map_timer: bool,
    /// Minutes the experience rate mostly averages over (the half-life of its weighting), one of
    /// [`XP_RATE_WINDOWS`]: shorter reacts to a change of farming sooner, longer reads steadier.
    pub xp_rate_window_minutes: u16,
    /// Minutes between lookups of the account's private leagues while signed in, one of
    /// [`PRIVATE_LEAGUE_REFRESHES`], or `0` for none by themselves: then only at sign-in, when the
    /// settings window opens, and on «Обновить».
    pub private_leagues_refresh_minutes: u16,
    /// Update automatically: stay connected to the app's service and install new versions of the
    /// app and its game data as they come out (`crate::updates`). The field keeps its old name, so
    /// a file saved before still says what the player chose. The installer's privacy page can set
    /// it before the first start (`apply_installer_choices`).
    pub check_updates: bool,
    /// Send anonymous statistics (`crate::usage`): the app counts, as numbers, the time it runs
    /// while the game runs, its price checks and which features are used, and tells
    /// oracle.pushka.biz, under a random id of this installation. It goes by this setting alone:
    /// with updates off the app still reaches the service for it. Off: no id is made or sent,
    /// nothing is counted, and the first connection says only `nostats=1`
    /// (`auto_update::start`). On unless the player says otherwise -- except in a file saved before
    /// the setting, which takes the value of its `check_updates`, so that a player who turned
    /// updates off isn't made to send anything by updating ([`Settings::normalized`]). The
    /// installer's privacy page can set it before the first start (`apply_installer_choices`).
    pub statistics: bool,
    /// The player's marks on waystone modifiers -- EE2's map check -- by trade stat id, the same
    /// on every client language.
    #[serde(deserialize_with = "or_default")]
    pub waystone_marks: BTreeMap<String, WaystoneMark>,
    /// Hotkeys that type into the game: chat commands and stash searches, at most
    /// [`MAX_QUICK_ACTIONS`].
    #[serde(deserialize_with = "or_default")]
    pub quick_actions: Vec<QuickAction>,
    /// The player's saved regular expressions: a name to pick each by and the text the game's
    /// stash search takes, at most [`MAX_REGEXES`].
    #[serde(deserialize_with = "or_default")]
    pub regexes: Vec<SavedRegex>,
    /// How far from the inventory, and from the stash, the player dragged the price panel; a side
    /// without a place keeps the panel against its side panel, EE2's placement.
    #[serde(deserialize_with = "or_default")]
    pub panel_positions: PanelPositions,
    /// The onboarding tour (`ui::tour`) was finished or skipped. Until then it starts by itself
    /// at launch; after, only from «Помощь».
    pub tour_done: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: SETTINGS_VERSION,
            league: LeagueChoice::default(),
            client_language: ClientLanguage::default(),
            interface_language: InterfaceLanguage::default(),
            autostart: false,
            app_icon: AppIcon::default(),
            hotkey: Hotkey::default(),
            listing_status: ListingStatusChoice::default(),
            show_seller_column: true,
            close_on_click_outside: false,
            remnant_prices: true,
            ui_scale: 1.0,
            xp_overlay: true,
            xp_show_percent: false,
            xp_map_timer: true,
            xp_rate_window_minutes: 10,
            private_leagues_refresh_minutes: 60,
            check_updates: true,
            statistics: true,
            waystone_marks: BTreeMap::new(),
            // The command every player types most, ready for a hotkey.
            quick_actions: vec![QuickAction {
                kind: QuickActionKind::ChatCommand,
                text: "/hideout".to_owned(),
                hotkey: None,
            }],
            regexes: Vec::new(),
            panel_positions: PanelPositions::default(),
            tour_done: false,
        }
    }
}

impl Settings {
    /// A loaded file under this version's rules: an older layout's values carried over, the
    /// current layout version (what a save writes back), numbers inside the ranges the settings
    /// window offers, and the default hotkey in place of one [`Hotkey::check`] rejects -- a
    /// hand-edited file can hold anything.
    fn normalized(mut self) -> Settings {
        // Version 1 searched in-person sellers too by default. A file still on that default moves
        // to instant buyout once: saved as version 2 from then on, a player's switch back stays.
        if self.version < 2 && self.listing_status == ListingStatusChoice::Available {
            self.listing_status = ListingStatusChoice::Securable;
        }
        // Before version 4 there was no statistics setting: the file says nothing of it, which
        // reads as the default, on. A player who turned updates off has chosen to stay away from
        // the service, so for them it starts off; saved as version 4 from then on, their switch
        // either way stays.
        if self.version < 4 {
            self.statistics = self.check_updates;
        }
        // Version 2 kept the panel's left edge, which the UI scale moved the panel's other side
        // from: the panel goes back against the inventory and the stash once.
        if self.version < 3 {
            self.panel_positions = PanelPositions::default();
        }
        self.version = SETTINGS_VERSION;
        // A private league as picked, minus the spaces around it; an empty one is no choice.
        self.league = match std::mem::take(&mut self.league) {
            LeagueChoice::Custom(name) if name.trim().is_empty() => LeagueChoice::Auto,
            LeagueChoice::Custom(name) => LeagueChoice::Custom(name.trim().to_owned()),
            choice => choice,
        };
        self.ui_scale = self.ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE);
        // The nearest offered window: a hand-edited 15 reads as 10 or 20, whichever is closer.
        self.xp_rate_window_minutes = XP_RATE_WINDOWS
            .into_iter()
            .min_by_key(|window| window.abs_diff(self.xp_rate_window_minutes))
            .unwrap_or(10);
        // Never stays never; any other the nearest offered: a hand-edited 5 reads as 15.
        if self.private_leagues_refresh_minutes > 0 {
            let minutes = self.private_leagues_refresh_minutes;
            self.private_leagues_refresh_minutes = PRIVATE_LEAGUE_REFRESHES
                .into_iter()
                .min_by_key(|offered| offered.abs_diff(minutes))
                .unwrap_or(60);
        }
        if self.hotkey.check().is_err() {
            self.hotkey = Hotkey::default();
        }
        // Actions keep only a usable hotkey that nothing earlier in the list, the price check
        // included, already has.
        let mut taken = vec![self.hotkey];
        self.quick_actions.retain_mut(|action| {
            action.text = action.text.trim().to_owned();
            if let Some(hotkey) = action.hotkey {
                if hotkey.check().is_err() || taken.contains(&hotkey) {
                    action.hotkey = None;
                } else {
                    taken.push(hotkey);
                }
            }
            !action.text.is_empty()
        });
        self.quick_actions.truncate(MAX_QUICK_ACTIONS);
        // A regular expression without a text is nothing to paste; the name may be empty, the
        // text itself then names it in the list.
        self.regexes.retain_mut(|regex| {
            regex.name = regex.name.trim().to_owned();
            regex.text = regex.text.trim().to_owned();
            !regex.text.is_empty()
        });
        self.regexes.truncate(MAX_REGEXES);
        // A regular expression's key, like a quick action's: only a usable one that nothing
        // earlier -- the price check, an action, an earlier expression -- already has.
        for regex in self.regexes.iter_mut() {
            if let Some(hotkey) = regex.hotkey {
                if hotkey.check().is_err() || taken.contains(&hotkey) {
                    regex.hotkey = None;
                } else {
                    taken.push(hotkey);
                }
            }
        }
        self
    }

    /// How long after one lookup of the account's private leagues the next comes by itself;
    /// `None` for never.
    pub fn private_leagues_refresh(&self) -> Option<Duration> {
        (self.private_leagues_refresh_minutes > 0)
            .then(|| Duration::from_secs(u64::from(self.private_leagues_refresh_minutes) * 60))
    }
}

/// The most quick actions the settings keep.
pub const MAX_QUICK_ACTIONS: usize = 12;

/// A hotkey that types into the game for the player -- EE2's chat commands and stash searches.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct QuickAction {
    #[serde(default, deserialize_with = "or_default")]
    pub kind: QuickActionKind,
    /// The command (`/hideout`) or the search string (a poe2.re regex).
    #[serde(default)]
    pub text: String,
    /// `None` until the player records one.
    #[serde(default, deserialize_with = "or_default")]
    pub hotkey: Option<Hotkey>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionKind {
    /// Sent to the game's chat: Enter, the text, Enter.
    #[default]
    ChatCommand,
    /// Pasted into the open stash's (or a vendor's) search box: Ctrl+F, the text, Enter.
    StashSearch,
}

/// A saved regular expression: what the player calls it and the text the game's stash search
/// takes (a poe2.re regex). The name is for the player -- the list in the price panel shows it
/// above the text, which is the text itself when there's no name.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct SavedRegex {
    /// The name the player gives it; empty means the text names it.
    #[serde(default)]
    pub name: String,
    /// The text pasted into the game's search box.
    #[serde(default)]
    pub text: String,
    /// The key that types it into the game, as a quick action's key types its text.
    /// `None` until the player records one.
    #[serde(default, deserialize_with = "or_default")]
    pub hotkey: Option<Hotkey>,
}

/// How the player rates a waystone modifier; a checked waystone shows its marked mods in the
/// mark's colour.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum WaystoneMark {
    /// Worth skipping the map for.
    Danger,
    /// Worth a second look.
    Warning,
    /// Worth running the map for.
    Wanted,
}

impl WaystoneMark {
    /// The mark a click moves to: none, danger, warning, wanted, and back to none.
    pub fn next(mark: Option<WaystoneMark>) -> Option<WaystoneMark> {
        match mark {
            None => Some(WaystoneMark::Danger),
            Some(WaystoneMark::Danger) => Some(WaystoneMark::Warning),
            Some(WaystoneMark::Warning) => Some(WaystoneMark::Wanted),
            Some(WaystoneMark::Wanted) => None,
        }
    }
}

/// Which league searches run in.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum LeagueChoice {
    /// The trade site's current league: the first one `GET /api/trade2/data/leagues` lists.
    #[default]
    Auto,
    /// A league the player picked by name from the trade site's list.
    Named(String),
    /// A private league (`My League (PL12345)`), which the trade site's list never shows: one of
    /// the signed-in account's own, as the league menus offer them (`league_chip::menu`) --
    /// searched as named, listed or not. The site answers searches in it only for a signed-in
    /// player (`crate::session`).
    Custom(String),
}

impl LeagueChoice {
    /// The league to search, given the trade site's leagues in its order. A picked league the site
    /// no longer lists (it ended) gives way to the current one; without a list (it failed to load)
    /// the pick is used as is. A private league is always used as named. `None` only for `Auto`
    /// without a list.
    pub fn resolve<'a>(&'a self, listed: &'a [String]) -> Option<&'a str> {
        match self {
            LeagueChoice::Custom(name) if !name.trim().is_empty() => Some(name.trim()),
            LeagueChoice::Named(name) if listed.is_empty() || listed.contains(name) => {
                Some(name.as_str())
            }
            _ => listed.first().map(String::as_str),
        }
    }
}

/// The game client's language, which copied item text arrives in.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClientLanguage {
    /// Recognized from each copied item's first line (`item_parser::detect_item_language`).
    #[default]
    Auto,
    Russian,
    English,
}

impl ClientLanguage {
    /// The language to parse copied items in; `None` for [`ClientLanguage::Auto`]: detect it.
    pub fn item_language(self) -> Option<ItemLanguage> {
        match self {
            ClientLanguage::Auto => None,
            ClientLanguage::Russian => Some(ItemLanguage::Russian),
            ClientLanguage::English => Some(ItemLanguage::English),
        }
    }
}

/// The language of the app's own words: labels, messages, number formats (`crate::i18n`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceLanguage {
    /// The game client's language, or before the game's first run the Windows display language
    /// (`i18n::resolve`).
    #[default]
    Auto,
    Russian,
    English,
}

/// Where the running app shows itself (`app::sync_presence`): its icon in the notification area,
/// a button on the taskbar (`platform::taskbar`), or both.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppIcon {
    #[default]
    Tray,
    Taskbar,
    Both,
}

impl AppIcon {
    /// Whether the notification-area icon shows.
    pub fn tray(self) -> bool {
        matches!(self, AppIcon::Tray | AppIcon::Both)
    }

    /// Whether the taskbar button shows.
    pub fn taskbar(self) -> bool {
        matches!(self, AppIcon::Taskbar | AppIcon::Both)
    }
}

/// The sellers a price check searches: the choices the panel's "Продавцы" chip steps through
/// (`PriceCheckApp::cycle_listing_status`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ListingStatusChoice {
    /// Instant buyout and in person.
    Available,
    /// Instant buyout only: the game's own auction sells without the seller online.
    #[default]
    Securable,
    /// In person, seller online.
    Online,
    /// Offline sellers too.
    Any,
}

impl From<ListingStatusChoice> for ListingStatus {
    fn from(choice: ListingStatusChoice) -> Self {
        match choice {
            ListingStatusChoice::Available => ListingStatus::Available,
            ListingStatusChoice::Securable => ListingStatus::Securable,
            ListingStatusChoice::Online => ListingStatus::Online,
            ListingStatusChoice::Any => ListingStatus::Any,
        }
    }
}

/// The price-check hotkey: Ctrl, Shift and Alt, each held or not, plus one [`KeyName`].
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkey {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    pub key: KeyName,
}

impl Default for Hotkey {
    /// `Ctrl+E`, the binding the player already uses in EE2.
    fn default() -> Self {
        Hotkey {
            ctrl: true,
            shift: false,
            alt: false,
            key: KeyName(b'E'),
        }
    }
}

/// Why a combination can't be the price-check hotkey. A registered global hotkey takes its
/// combination away from every program while the app runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HotkeyProblem {
    /// A letter, a digit or Space without Ctrl or Alt: that key (or, with Shift, its capital)
    /// would stop typing everywhere, game chat included. F-keys may stand alone.
    NeedsModifier,
    /// Ctrl with C: the price check itself makes the game copy the item by sending Ctrl+C or
    /// Ctrl+Alt+C (`platform::synth_input`), and a hotkey on it would swallow that very copy.
    CopyCombo,
    /// Alt with F4: closing the focused window, the game included.
    CloseCombo,
}

impl Hotkey {
    /// Whether this combination can be registered as the price-check hotkey.
    pub fn check(self) -> Result<(), HotkeyProblem> {
        if self.ctrl && self.key == KeyName(b'C') {
            Err(HotkeyProblem::CopyCombo)
        } else if self.alt && self.key == KeyName(VK_F1 + 3) {
            Err(HotkeyProblem::CloseCombo)
        } else if !self.key.is_function_key() && !self.ctrl && !self.alt {
            Err(HotkeyProblem::NeedsModifier)
        } else {
            Ok(())
        }
    }

    /// The hotkey for `GlobalHotKeyManager::register`/`unregister`.
    pub fn to_global(self) -> HotKey {
        let mut modifiers = Modifiers::empty();
        modifiers.set(Modifiers::CONTROL, self.ctrl);
        modifiers.set(Modifiers::SHIFT, self.shift);
        modifiers.set(Modifiers::ALT, self.alt);
        HotKey::new(Some(modifiers), self.key.code())
    }
}

/// `Ctrl+Shift+Alt+E` -- the modifiers held, in [`modifier_names`] order, then the key.
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for name in modifier_names(self.ctrl, self.shift, self.alt) {
            write!(f, "{name}+")?;
        }
        write!(f, "{}", self.key)
    }
}

/// The names of the held modifiers in the order hotkeys spell them: `Ctrl`, `Shift`, `Alt`.
pub fn modifier_names(ctrl: bool, shift: bool, alt: bool) -> impl Iterator<Item = &'static str> {
    [(ctrl, "Ctrl"), (shift, "Shift"), (alt, "Alt")]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
}

/// Windows' virtual-key code for F1; F2-F12 follow it (`winuser.h`: `VK_F1` 0x70 .. `VK_F12` 0x7B).
const VK_F1: u8 = 0x70;
const VK_F12: u8 = VK_F1 + 11;
/// Windows' virtual-key code for Space, and its label.
const VK_SPACE: u8 = 0x20;
const SPACE: &str = "Space";

/// A hotkey's main key: a letter A-Z, a digit 0-9, Space (player report #31) or F1-F12 -- keys
/// `RegisterHotKey` takes as they are, and letters stay on the same physical keys in the Russian
/// layout. Held as its Windows virtual-key code (letters and digits are their ASCII codes); stored
/// as its label, `"E"`, `"7"`, `"Space"` or `"F5"`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct KeyName(u8);

impl KeyName {
    /// The key a label names, in either case: `"E"`/`"e"`, `"7"`, `"Space"`/`"space"`,
    /// `"F5"`/`"f5"` -- this type's own labels and GPUI's key names (`Keystroke::key`, lower case).
    pub fn from_label(label: &str) -> Option<KeyName> {
        match *label.as_bytes() {
            [c] if c.is_ascii_alphanumeric() => Some(KeyName(c.to_ascii_uppercase())),
            [b'F' | b'f', digit @ b'1'..=b'9'] => Some(KeyName(VK_F1 + (digit - b'1'))),
            [b'F' | b'f', b'1', digit @ b'0'..=b'2'] => Some(KeyName(VK_F1 + 9 + (digit - b'0'))),
            _ => label
                .eq_ignore_ascii_case(SPACE)
                .then_some(KeyName(VK_SPACE)),
        }
    }

    /// The key with this Windows virtual-key code, if it's one of the supported keys.
    pub fn from_virtual_key(vk: u16) -> Option<KeyName> {
        let vk = u8::try_from(vk).ok()?;
        (vk.is_ascii_uppercase()
            || vk.is_ascii_digit()
            || vk == VK_SPACE
            || (VK_F1..=VK_F12).contains(&vk))
        .then_some(KeyName(vk))
    }

    /// Windows' virtual-key code for the key.
    pub fn virtual_key(self) -> u16 {
        self.0.into()
    }

    fn is_function_key(self) -> bool {
        self.0 >= VK_F1
    }

    /// The key as `global-hotkey` names it.
    fn code(self) -> Code {
        const LETTERS: [Code; 26] = [
            Code::KeyA,
            Code::KeyB,
            Code::KeyC,
            Code::KeyD,
            Code::KeyE,
            Code::KeyF,
            Code::KeyG,
            Code::KeyH,
            Code::KeyI,
            Code::KeyJ,
            Code::KeyK,
            Code::KeyL,
            Code::KeyM,
            Code::KeyN,
            Code::KeyO,
            Code::KeyP,
            Code::KeyQ,
            Code::KeyR,
            Code::KeyS,
            Code::KeyT,
            Code::KeyU,
            Code::KeyV,
            Code::KeyW,
            Code::KeyX,
            Code::KeyY,
            Code::KeyZ,
        ];
        const DIGITS: [Code; 10] = [
            Code::Digit0,
            Code::Digit1,
            Code::Digit2,
            Code::Digit3,
            Code::Digit4,
            Code::Digit5,
            Code::Digit6,
            Code::Digit7,
            Code::Digit8,
            Code::Digit9,
        ];
        const FUNCTION_KEYS: [Code; 12] = [
            Code::F1,
            Code::F2,
            Code::F3,
            Code::F4,
            Code::F5,
            Code::F6,
            Code::F7,
            Code::F8,
            Code::F9,
            Code::F10,
            Code::F11,
            Code::F12,
        ];
        match self.0 {
            b'A'..=b'Z' => LETTERS[usize::from(self.0 - b'A')],
            b'0'..=b'9' => DIGITS[usize::from(self.0 - b'0')],
            VK_SPACE => Code::Space,
            vk => FUNCTION_KEYS[usize::from(vk - VK_F1)],
        }
    }
}

impl fmt::Display for KeyName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            VK_SPACE => f.write_str(SPACE),
            _ if self.is_function_key() => write!(f, "F{}", self.0 - VK_F1 + 1),
            ascii => write!(f, "{}", char::from(ascii)),
        }
    }
}

impl TryFrom<String> for KeyName {
    type Error = String;

    fn try_from(label: String) -> Result<Self, Self::Error> {
        KeyName::from_label(&label).ok_or_else(|| format!("unsupported hotkey key {label:?}"))
    }
}

impl From<KeyName> for String {
    fn from(key: KeyName) -> Self {
        key.to_string()
    }
}

/// Reads a choice this version doesn't know -- a variant or key a newer version added, read back
/// after a downgrade -- as the type's default instead of failing the whole file. Only for types
/// whose `Default` is also their [`Settings::default`] value.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

/// This user's settings: the saved file, or defaults when there is none or it's unusable (see the
/// module doc). Values come back within the ranges the settings window offers.
pub fn load() -> Settings {
    match paths::settings_file() {
        Some(path) => load_from(&path),
        None => Settings::default(),
    }
}

/// The settings as the next start would have them, touching nothing: for a process that must leave
/// the player's files as they are -- the uninstaller's copy (`usage::uninstall_report`). What
/// [`load`] reads, and the installer's choices not yet applied ([`apply_installer_choices`]) over
/// it, but no file set aside, no choice's file deleted, nothing saved. `None` when the settings
/// file is there and can't be read or understood: what the player chose is then not known, and
/// the caller mustn't assume it.
pub fn peek() -> Option<Settings> {
    peek_from(
        paths::settings_file().as_deref(),
        &paths::update_choice_file(),
        &paths::statistics_choice_file(),
    )
}

fn peek_from(settings: Option<&Path>, updates: &Path, statistics: &Path) -> Option<Settings> {
    let mut peeked = match settings.map(fs::read_to_string) {
        None => Settings::default(),
        Some(Ok(text)) => serde_json::from_str::<Settings>(&text).ok()?.normalized(),
        Some(Err(err)) if err.kind() == io::ErrorKind::NotFound => Settings::default(),
        Some(Err(_)) => return None,
    };
    for (marker, choice) in [(updates, UPDATES), (statistics, STATISTICS)] {
        let left = fs::read_to_string(marker).ok();
        match left.as_deref().map(str::trim) {
            Some("on") => (choice.set)(&mut peeked, true),
            Some("off") => (choice.set)(&mut peeked, false),
            _ => {}
        }
    }
    Some(peeked)
}

/// Writes `settings` for [`load`] to find: into a temporary file, flushed to disk, then renamed over
/// the old one, so a crash or power loss mid-save leaves the previous settings, never half of the
/// new ones.
pub fn save(settings: &Settings) -> Result<()> {
    let path =
        paths::settings_file().ok_or_else(|| anyhow!("no settings directory for this user"))?;
    save_to(&path, settings)
}

/// Applies the choices the installer's privacy page left for this start in
/// `paths::update_choice_file` («Обновлять автоматически») and `paths::statistics_choice_file`
/// («Отправлять анонимную статистику»), for each one it left (`packaging/installer.nsi`: an
/// interactive install writes them, a silent one -- an update, winget -- doesn't): `on` or `off`,
/// whitespace around it ignored. A choice becomes its setting and is saved, and only then is its
/// file deleted: it applies once, and what the player changes in the settings window later
/// stands. A save that fails keeps the file for the next start, and this run uses the choice all
/// the same. A file that says anything else is deleted with a warning and changes nothing, as no
/// file does.
///
/// Call it right after [`load`], before anything reads the settings: with updates off the app
/// never connects to oracle.pushka.biz for them (`crate::updates`), and with statistics off it
/// makes no id and counts nothing (`crate::usage`).
pub fn apply_installer_choices(settings: &mut Settings) {
    apply_choice_with(&paths::update_choice_file(), UPDATES, settings, save);
    apply_choice_with(&paths::statistics_choice_file(), STATISTICS, settings, save);
}

/// One of the installer's privacy-page boxes: what the log calls it, and the setting it decides.
#[derive(Clone, Copy)]
struct Choice {
    name: &'static str,
    set: fn(&mut Settings, bool),
}

const UPDATES: Choice = Choice {
    name: "Update automatically",
    set: |settings, on| settings.check_updates = on,
};

const STATISTICS: Choice = Choice {
    name: "Send anonymous statistics",
    set: |settings, on| settings.statistics = on,
};

fn load_from(path: &Path) -> Settings {
    let parsed = match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Settings>(&text).map_err(anyhow::Error::from),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Settings::default(),
        Err(err) => Err(err.into()),
    };
    match parsed {
        Ok(settings) => settings.normalized(),
        Err(err) => {
            let backup = path.with_extension("json.bak");
            log::warn!(
                "{} is unusable ({err:#}), setting it aside as {} and using defaults",
                path.display(),
                backup.display()
            );
            if let Err(err) = fs::rename(path, &backup) {
                log::warn!("setting {} aside failed: {err}", path.display());
            }
            Settings::default()
        }
    }
}

fn save_to(path: &Path, settings: &Settings) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("{} has no parent directory", path.display()))?;
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let body = serde_json::to_vec_pretty(settings).context("serializing settings")?;
    let temp = path.with_extension("json.tmp");
    let mut file = File::create(&temp).with_context(|| format!("creating {}", temp.display()))?;
    file.write_all(&body)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", temp.display()))?;
    // Windows can't rename a file that is still open.
    drop(file);
    fs::rename(&temp, path).with_context(|| format!("replacing {}", path.display()))
}

/// [`apply_installer_choices`] for the box `choice`, left in the file `marker`, the settings saved
/// by `save`.
fn apply_choice_with(
    marker: &Path,
    choice: Choice,
    settings: &mut Settings,
    save: impl FnOnce(&Settings) -> Result<()>,
) {
    let bytes = match fs::read(marker) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return,
        Err(err) => {
            log::warn!(
                "{} can't be read ({err}), the installer's choice waits for the next start",
                marker.display()
            );
            return;
        }
    };
    let on = match std::str::from_utf8(&bytes).map(str::trim) {
        Ok("on") => true,
        Ok("off") => false,
        _ => {
            let seen = String::from_utf8_lossy(&bytes[..bytes.len().min(32)]);
            log::warn!(
                "{} says {seen:?}, which is neither on nor off: deleting it, the settings stay",
                marker.display()
            );
            delete_choice(marker);
            return;
        }
    };
    (choice.set)(settings, on);
    log::info!(
        "the installer's choice is applied: {} {}",
        choice.name,
        if on { "on" } else { "off" }
    );
    match save(settings) {
        Ok(()) => delete_choice(marker),
        Err(err) => log::warn!(
            "saving the installer's choice failed ({err:#}), it is applied again at the next start"
        ),
    }
}

fn delete_choice(marker: &Path) {
    if let Err(err) = fs::remove_file(marker) {
        log::warn!("deleting {} failed: {err}", marker.display());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A fresh directory under the system temp dir, removed on drop: this crate has no `tempfile`
    /// dependency, the same hand-rolled scheme as `trade_client::cache`'s tests.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            TempDir(std::env::temp_dir().join(format!(
                "poe2-oracle-settings-test-{}-{n}",
                std::process::id()
            )))
        }

        /// Nested, so saving also has to create the directories.
        fn settings_file(&self) -> PathBuf {
            self.0.join("config").join("settings.json")
        }

        /// The installer's markers (`apply_installer_choices`), nested like the real ones.
        fn update_choice_file(&self) -> PathBuf {
            self.0.join("data").join("update-choice")
        }

        fn statistics_choice_file(&self) -> PathBuf {
            self.0.join("data").join("statistics-choice")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_file(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn key(label: &str) -> KeyName {
        KeyName::from_label(label).unwrap()
    }

    #[test]
    fn saved_settings_load_back() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        assert_eq!(load_from(&path), Settings::default(), "no file yet");

        let settings = Settings {
            league: LeagueChoice::Named("HC Forbidden Rites".to_owned()),
            client_language: ClientLanguage::Russian,
            autostart: true,
            app_icon: AppIcon::Both,
            hotkey: Hotkey {
                ctrl: false,
                shift: true,
                alt: true,
                key: key("7"),
            },
            listing_status: ListingStatusChoice::Any,
            show_seller_column: false,
            close_on_click_outside: true,
            remnant_prices: false,
            ui_scale: 1.25,
            xp_overlay: false,
            xp_show_percent: true,
            xp_map_timer: false,
            xp_rate_window_minutes: 30,
            private_leagues_refresh_minutes: 0,
            check_updates: false,
            statistics: false,
            waystone_marks: BTreeMap::from([
                ("explicit.stat_1".to_owned(), WaystoneMark::Danger),
                ("explicit.stat_2".to_owned(), WaystoneMark::Wanted),
            ]),
            panel_positions: PanelPositions {
                inventory: Some(0.3125),
                stash: None,
            },
            ..Settings::default()
        };
        save_to(&path, &settings).unwrap();
        assert_eq!(load_from(&path), settings);
        assert!(
            !path.with_extension("json.tmp").exists(),
            "the temporary file becomes the settings file"
        );
    }

    #[test]
    fn missing_fields_take_defaults_and_unknown_ones_are_ignored() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(
            &path,
            r#"{"hotkey": {"alt": true, "key": "F5"}, "show_seller_column": false, "added_later": [1, 2]}"#,
        );

        let expected = Settings {
            hotkey: Hotkey {
                ctrl: false,
                shift: false,
                alt: true,
                key: key("F5"),
            },
            show_seller_column: false,
            ..Settings::default()
        };
        assert_eq!(load_from(&path), expected);
        assert!(
            !load_from(&path).close_on_click_outside,
            "a file from before the setting keeps Esc and × as the only ways to close the panel"
        );
        assert!(
            load_from(&path).remnant_prices,
            "a file from before the setting shows the prices beside a remnant's book"
        );
    }

    #[test]
    fn corrupt_file_is_set_aside_for_defaults() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(&path, r#"{"league": "#);

        assert_eq!(load_from(&path), Settings::default());
        assert!(!path.exists(), "the next save must not find it in the way");
        assert_eq!(
            fs::read_to_string(path.with_extension("json.bak")).unwrap(),
            r#"{"league": "#
        );
    }

    #[test]
    fn unknown_choice_falls_back_alone() {
        // Choices a newer version might write, read back after a downgrade.
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(
            &path,
            r#"{
                "league": {"named": "Standard"},
                "client_language": "german",
                "hotkey": {"ctrl": true, "key": "NumPad1"},
                "listing_status": "online_league",
                "app_icon": "dock",
                "xp_overlay": false
            }"#,
        );

        let expected = Settings {
            league: LeagueChoice::Named("Standard".to_owned()),
            xp_overlay: false,
            ..Settings::default()
        };
        assert_eq!(load_from(&path), expected);
        assert!(path.exists(), "a readable file stays where it is");
    }

    #[test]
    fn a_version_1_file_loads_with_instant_buyout_once() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        // As version 1 saved it, with the value tolerance and the buyers' requests it had then.
        write_file(
            &path,
            r#"{
                "version": 1,
                "league": {"named": "Standard"},
                "client_language": "russian",
                "autostart": false,
                "hotkey": {"ctrl": true, "shift": false, "alt": false, "key": "E"},
                "search_tolerance_percent": 10,
                "listing_status": "available",
                "show_seller_column": false,
                "ui_scale": 1.25,
                "xp_overlay": true,
                "xp_show_percent": false,
                "xp_map_timer": true,
                "xp_rate_window_minutes": 10,
                "check_updates": true,
                "waystone_marks": {"explicit.stat_1": "danger"},
                "quick_actions": [{"kind": "chat_command", "text": "/hideout", "hotkey": null}],
                "trade_requests": true,
                "trade_sound": true
            }"#,
        );
        let loaded = load_from(&path);
        assert!(path.exists(), "a readable old file stays where it is");
        assert_eq!(
            loaded,
            Settings {
                league: LeagueChoice::Named("Standard".to_owned()),
                client_language: ClientLanguage::Russian,
                listing_status: ListingStatusChoice::Securable,
                show_seller_column: false,
                ui_scale: 1.25,
                waystone_marks: BTreeMap::from([(
                    "explicit.stat_1".to_owned(),
                    WaystoneMark::Danger
                )]),
                ..Settings::default()
            }
        );

        // Saved in the current layout, the player's switch back to both kinds of sellers stays.
        let chosen = Settings {
            listing_status: ListingStatusChoice::Available,
            ..loaded
        };
        save_to(&path, &chosen).unwrap();
        assert_eq!(load_from(&path), chosen);

        // A version 1 file on another choice keeps it.
        write_file(&path, r#"{"version": 1, "listing_status": "online"}"#);
        assert_eq!(load_from(&path).listing_status, ListingStatusChoice::Online);
    }

    /// Version 2 kept the panel's left edge: its places are dropped once, a version 3 file's kept.
    #[test]
    fn a_version_2_file_drops_its_panel_places_once() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(
            &path,
            r#"{"version": 2, "panel_positions": {"inventory": 0.44, "stash": 0.41}}"#,
        );
        let loaded = load_from(&path);
        assert_eq!(loaded.panel_positions, PanelPositions::default());

        let dragged = Settings {
            panel_positions: PanelPositions {
                inventory: Some(0.01),
                stash: None,
            },
            ..loaded
        };
        save_to(&path, &dragged).unwrap();
        assert_eq!(load_from(&path), dragged);
    }

    #[test]
    fn a_private_league_loads_trimmed_and_an_empty_one_as_auto() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(&path, r#"{"league": {"custom": " My League (PL12345) "}}"#);
        assert_eq!(
            load_from(&path).league,
            LeagueChoice::Custom("My League (PL12345)".to_owned())
        );
        write_file(&path, r#"{"league": {"custom": "  "}}"#);
        assert_eq!(load_from(&path).league, LeagueChoice::Auto);
    }

    #[test]
    fn loaded_values_are_brought_into_range() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(
            &path,
            r#"{"version": 7, "ui_scale": 3.0, "hotkey": {"key": "E"}, "xp_rate_window_minutes": 27}"#,
        );
        let loaded = load_from(&path);
        assert_eq!(
            loaded.version, SETTINGS_VERSION,
            "a save writes this layout"
        );
        assert_eq!(loaded.ui_scale, MAX_UI_SCALE);
        assert_eq!(
            loaded.xp_rate_window_minutes, 30,
            "the nearest window offered"
        );
        assert_eq!(
            loaded.hotkey,
            Hotkey::default(),
            "a bare E fails Hotkey::check"
        );

        write_file(&path, r#"{"ui_scale": 0.1, "xp_rate_window_minutes": 0}"#);
        let loaded = load_from(&path);
        assert_eq!(loaded.ui_scale, MIN_UI_SCALE);
        assert_eq!(loaded.xp_rate_window_minutes, 5);

        // A league lookup "never" stays never; any other interval is the nearest offered.
        for (written, loaded) in [(0, 0), (5, 15), (40, 60), (1000, 360)] {
            write_file(
                &path,
                &format!(r#"{{"private_leagues_refresh_minutes": {written}}}"#),
            );
            assert_eq!(load_from(&path).private_leagues_refresh_minutes, loaded);
        }
    }

    #[test]
    fn quick_actions_keep_real_text_and_free_hotkeys_only() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        // Ctrl+E is the price check's; F5 is claimed twice; one entry has no text at all.
        write_file(
            &path,
            r#"{"quick_actions": [
                {"kind": "chat_command", "text": " /hideout ", "hotkey": {"key": "F5"}},
                {"kind": "stash_search", "text": "\"rare\"", "hotkey": {"key": "F5"}},
                {"kind": "chat_command", "text": "/exit", "hotkey": {"ctrl": true, "key": "E"}},
                {"kind": "stash_search", "text": "   ", "hotkey": {"key": "F6"}},
                {"kind": "teleport", "text": "/remaining"}
            ]}"#,
        );
        let actions = load_from(&path).quick_actions;
        let summary: Vec<_> = actions
            .iter()
            .map(|action| (action.kind, action.text.as_str(), action.hotkey))
            .collect();
        let f5 = Hotkey {
            ctrl: false,
            shift: false,
            alt: false,
            key: key("F5"),
        };
        assert_eq!(
            summary,
            [
                (QuickActionKind::ChatCommand, "/hideout", Some(f5)),
                (QuickActionKind::StashSearch, "\"rare\"", None),
                (QuickActionKind::ChatCommand, "/exit", None),
                // A kind this version doesn't know reads as a chat command.
                (QuickActionKind::ChatCommand, "/remaining", None),
            ]
        );
    }

    #[test]
    fn saved_regular_expressions_keep_their_text_and_drop_the_empty_ones() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(
            &path,
            r#"{"regexes": [
                {"name": " Runes ", "text": " r/\\bRune\\b/ "},
                {"name": "", "text": ""},
                {"text": "ilvl 84"}
            ]}"#,
        );
        assert_eq!(
            load_from(&path).regexes,
            [
                SavedRegex {
                    name: "Runes".to_owned(),
                    text: r"r/\bRune\b/".to_owned(),
                    hotkey: None,
                },
                SavedRegex {
                    name: String::new(),
                    text: "ilvl 84".to_owned(),
                    hotkey: None,
                },
            ],
            "the name and the text are trimmed, the empty one is dropped"
        );

        let settings = Settings {
            regexes: vec![SavedRegex {
                name: "Runes".to_owned(),
                text: r"r/\bRune\b/".to_owned(),
                hotkey: None,
            }],
            ..Settings::default()
        };
        save_to(&path, &settings).expect("saves");
        assert_eq!(
            load_from(&path).regexes,
            settings.regexes,
            "they load back as they were saved"
        );

        // More than the settings keep: the first ones stay.
        let many: Vec<SavedRegex> = (0..MAX_REGEXES + 5)
            .map(|index| SavedRegex {
                name: format!("{index}"),
                text: format!("r/{index}/"),
                hotkey: None,
            })
            .collect();
        write_file(
            &path,
            &serde_json::to_string(&Settings {
                regexes: many,
                ..Settings::default()
            })
            .expect("json"),
        );
        assert_eq!(
            load_from(&path).regexes.len(),
            MAX_REGEXES,
            "the list is capped"
        );
    }

    #[test]
    fn a_regular_expression_keeps_only_a_free_key() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        // The price check's key is Ctrl+E; F5 is asked for twice; a bare E is no key at all.
        write_file(
            &path,
            r#"{"regexes": [
                {"name": "one", "text": "r/one/", "hotkey": {"key": "F5"}},
                {"name": "two", "text": "r/two/", "hotkey": {"key": "F5"}},
                {"name": "three", "text": "r/three/", "hotkey": {"ctrl": true, "key": "E"}},
                {"name": "four", "text": "r/four/", "hotkey": {"key": "E"}},
                {"name": "five", "text": "r/five/", "hotkey": {"alt": true, "key": "7"}}
            ]}"#,
        );
        let keys: Vec<Option<Hotkey>> = load_from(&path)
            .regexes
            .iter()
            .map(|regex| regex.hotkey)
            .collect();
        assert_eq!(
            keys,
            [
                Some(Hotkey {
                    ctrl: false,
                    shift: false,
                    alt: false,
                    key: key("F5"),
                }),
                // The same key again: the first one keeps it.
                None,
                // The price check's key.
                None,
                // A bare key isn't one.
                None,
                Some(Hotkey {
                    ctrl: false,
                    shift: false,
                    alt: true,
                    key: key("7"),
                }),
            ]
        );
    }

    #[test]
    fn hotkey_rules() {
        let hotkey = |ctrl, shift, alt, label| Hotkey {
            ctrl,
            shift,
            alt,
            key: key(label),
        };
        assert_eq!(hotkey(true, false, false, "E").check(), Ok(()));
        assert_eq!(hotkey(false, false, true, "Q").check(), Ok(()));
        assert_eq!(hotkey(false, false, false, "F5").check(), Ok(()));
        assert_eq!(hotkey(true, true, false, "4").check(), Ok(()));
        assert_eq!(hotkey(true, false, false, "Space").check(), Ok(()));
        assert_eq!(
            hotkey(false, false, false, "E").check(),
            Err(HotkeyProblem::NeedsModifier)
        );
        assert_eq!(
            hotkey(false, true, false, "1").check(),
            Err(HotkeyProblem::NeedsModifier)
        );
        assert_eq!(
            hotkey(false, false, false, "Space").check(),
            Err(HotkeyProblem::NeedsModifier),
            "the dodge roll's own key"
        );
        assert_eq!(
            hotkey(true, false, true, "C").check(),
            Err(HotkeyProblem::CopyCombo)
        );
        assert_eq!(
            hotkey(false, false, true, "F4").check(),
            Err(HotkeyProblem::CloseCombo)
        );
        assert_eq!(
            hotkey(true, true, true, "E").to_string(),
            "Ctrl+Shift+Alt+E"
        );
    }

    #[test]
    fn every_key_registers_as_itself() {
        let labels = ('A'..='Z')
            .chain('0'..='9')
            .map(String::from)
            .chain((1..=12).map(|n| format!("F{n}")))
            .chain(["Space".to_owned()]);
        for label in labels {
            let parsed = key(&label);
            assert_eq!(parsed.to_string(), label);
            assert_eq!(KeyName::from_label(&label.to_lowercase()), Some(parsed));
            assert_eq!(
                KeyName::from_virtual_key(parsed.virtual_key()),
                Some(parsed)
            );
            // global-hotkey's own label parser is the independent reference for the code table.
            let registered = Hotkey {
                ctrl: false,
                shift: false,
                alt: false,
                key: parsed,
            }
            .to_global();
            assert_eq!(
                registered,
                HotKey::try_from(label.as_str()).unwrap(),
                "{label}"
            );
        }
        assert_eq!(key("E").virtual_key(), 0x45);
        assert_eq!(key("F12").virtual_key(), 0x7B);
        assert_eq!(key("Space").virtual_key(), 0x20);
        for rejected in ["", " ", "F0", "F13", "f1 ", "Й", "Esc", "10"] {
            assert_eq!(KeyName::from_label(rejected), None, "{rejected:?}");
        }
    }

    #[test]
    fn league_choice_resolves_against_the_listed_leagues() {
        let listed = ["Forbidden Rites", "HC Forbidden Rites", "Standard"].map(String::from);
        let named = |name: &str| LeagueChoice::Named(name.to_owned());
        assert_eq!(LeagueChoice::Auto.resolve(&listed), Some("Forbidden Rites"));
        assert_eq!(named("Standard").resolve(&listed), Some("Standard"));
        assert_eq!(
            named("Dawn of the Hunt").resolve(&listed),
            Some("Forbidden Rites"),
            "an ended league gives way to the current one"
        );
        assert_eq!(named("Standard").resolve(&[]), Some("Standard"));
        assert_eq!(LeagueChoice::Auto.resolve(&[]), None);
        let custom = LeagueChoice::Custom("My League (PL12345)".to_owned());
        assert_eq!(
            custom.resolve(&listed),
            Some("My League (PL12345)"),
            "a private league is never listed, and searched anyway"
        );
        assert_eq!(custom.resolve(&[]), Some("My League (PL12345)"));
    }

    /// `apply_installer_choices` on the files of `dir`, saving where the app would.
    fn apply_choice(dir: &TempDir, settings: &mut Settings) {
        let path = dir.settings_file();
        let save = |settings: &Settings| save_to(&path, settings);
        apply_choice_with(&dir.update_choice_file(), UPDATES, settings, save);
        apply_choice_with(&dir.statistics_choice_file(), STATISTICS, settings, save);
    }

    fn updates_off() -> Settings {
        Settings {
            check_updates: false,
            ..Settings::default()
        }
    }

    #[test]
    fn the_installers_off_turns_updates_off_and_is_saved() {
        let dir = TempDir::new();
        write_file(&dir.update_choice_file(), "off");
        let mut settings = load_from(&dir.settings_file());
        assert!(
            settings.check_updates,
            "on unless the player says otherwise"
        );

        apply_choice(&dir, &mut settings);

        assert_eq!(
            settings,
            updates_off(),
            "this run uses it, and nothing else changes"
        );
        assert_eq!(
            load_from(&dir.settings_file()),
            updates_off(),
            "the next start reads it back"
        );
        assert!(!dir.update_choice_file().exists(), "applied once");
    }

    #[test]
    fn the_installers_on_turns_saved_off_updates_back_on() {
        let dir = TempDir::new();
        save_to(&dir.settings_file(), &updates_off()).unwrap();
        write_file(&dir.update_choice_file(), "on");
        let mut settings = load_from(&dir.settings_file());
        assert!(!settings.check_updates);

        apply_choice(&dir, &mut settings);

        assert_eq!(settings, Settings::default());
        assert_eq!(load_from(&dir.settings_file()), Settings::default());
        assert!(!dir.update_choice_file().exists(), "applied once");
    }

    #[test]
    fn a_choice_applies_once_and_the_players_later_change_stands() {
        let dir = TempDir::new();
        write_file(&dir.update_choice_file(), "off");
        let mut settings = Settings::default();
        apply_choice(&dir, &mut settings);
        assert!(!settings.check_updates, "the installer's choice");

        // The player switches updates on again in the settings window, which saves it...
        settings.check_updates = true;
        save_to(&dir.settings_file(), &settings).unwrap();

        // ...and the next start finds nothing to undo that.
        let mut next = load_from(&dir.settings_file());
        apply_choice(&dir, &mut next);
        assert!(next.check_updates);
    }

    #[test]
    fn whitespace_around_the_installers_choice_is_ignored() {
        for (text, on) in [("off\r\n", false), (" on\n", true), ("\toff ", false)] {
            let dir = TempDir::new();
            write_file(&dir.update_choice_file(), text);
            let mut settings = Settings {
                check_updates: !on,
                ..Settings::default()
            };
            apply_choice(&dir, &mut settings);
            assert_eq!(settings.check_updates, on, "{text:?}");
        }
    }

    #[test]
    fn an_unknown_installer_choice_changes_nothing_and_is_deleted() {
        // "on" as UTF-16 with its byte order mark: not what the installer writes, but a plausible
        // way for it to go wrong.
        let utf16 = [0xFF, 0xFE, b'o', 0, b'n', 0];
        let unknown: [&[u8]; 5] = [b"", b"maybe", b"on off", b"onoff", &utf16];
        for start in [true, false] {
            for bytes in unknown {
                let dir = TempDir::new();
                let marker = dir.update_choice_file();
                fs::create_dir_all(marker.parent().unwrap()).unwrap();
                fs::write(&marker, bytes).unwrap();
                let mut settings = Settings {
                    check_updates: start,
                    ..Settings::default()
                };

                apply_choice(&dir, &mut settings);

                assert_eq!(settings.check_updates, start, "{bytes:?}");
                assert!(!marker.exists(), "{bytes:?} would only say the same again");
                assert!(!dir.settings_file().exists(), "{bytes:?}: nothing to save");
            }
        }
    }

    #[test]
    fn no_installer_choice_changes_nothing() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        // Not the shape a save writes, so that a save would show.
        let saved = r#"{"check_updates": false}"#;
        write_file(&path, saved);
        for start in [true, false] {
            let mut settings = Settings {
                check_updates: start,
                ..Settings::default()
            };
            apply_choice(&dir, &mut settings);
            assert_eq!(settings.check_updates, start);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), saved, "not saved");
        assert!(!dir.update_choice_file().exists());
    }

    #[test]
    fn a_choice_that_could_not_be_saved_waits_for_the_next_start() {
        let dir = TempDir::new();
        write_file(&dir.update_choice_file(), "off");
        // A file where the settings folder should be: the save can't create the folder.
        let in_the_way = dir.0.join("config");
        write_file(&in_the_way, "in the way");
        let mut settings = Settings::default();

        apply_choice(&dir, &mut settings);
        assert!(
            !settings.check_updates,
            "this run uses the choice all the same"
        );
        assert_eq!(
            fs::read_to_string(dir.update_choice_file()).unwrap(),
            "off",
            "and the file stays"
        );

        // The next start, with the way clear.
        fs::remove_file(&in_the_way).unwrap();
        let mut next = load_from(&dir.settings_file());
        assert!(next.check_updates);
        apply_choice(&dir, &mut next);
        assert!(!next.check_updates);
        assert_eq!(load_from(&dir.settings_file()), updates_off());
        assert!(!dir.update_choice_file().exists());
    }

    /// `packaging/installer.nsi` reads the file line by line and ticks its «Update automatically»
    /// box unless one line holds exactly this text.
    #[test]
    fn a_saved_off_is_spelled_the_way_the_installer_looks_for_it() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        let holds_off = || {
            fs::read_to_string(&path)
                .unwrap()
                .lines()
                .any(|line| line.contains(r#""check_updates": false"#))
        };
        save_to(&path, &Settings::default()).unwrap();
        assert!(!holds_off());
        save_to(&path, &updates_off()).unwrap();
        assert!(holds_off());
    }

    #[test]
    fn a_new_install_sends_statistics_unless_told_otherwise() {
        assert!(Settings::default().statistics);
        assert!(
            load_from(&TempDir::new().settings_file()).statistics,
            "no file yet"
        );
    }

    #[test]
    fn a_file_from_before_statistics_takes_the_value_of_its_updates() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        // As version 3 saved them, with no `statistics` yet: a player who turned updates off must
        // not start sending by updating the app.
        for updates in [false, true] {
            write_file(
                &path,
                &format!(r#"{{"version": 3, "check_updates": {updates}}}"#),
            );
            let loaded = load_from(&path);
            assert_eq!(loaded.check_updates, updates);
            assert_eq!(loaded.statistics, updates, "updates {updates}");
        }
        // One that says nothing of updates either has them on, so statistics too.
        write_file(&path, r#"{"version": 3}"#);
        assert!(load_from(&path).statistics);
        // Every older layout converts the same way.
        write_file(&path, r#"{"version": 1, "check_updates": false}"#);
        assert!(!load_from(&path).statistics);
    }

    #[test]
    fn the_converted_value_is_saved_and_the_players_later_switch_stands() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        write_file(&path, r#"{"version": 3, "check_updates": false}"#);
        let loaded = load_from(&path);
        assert!(!loaded.statistics);
        assert_eq!(loaded.version, SETTINGS_VERSION);

        // The player turns statistics on, updates staying off. The file now has the new layout's
        // version, which converts nothing.
        let chosen = Settings {
            statistics: true,
            ..loaded
        };
        save_to(&path, &chosen).unwrap();
        let again = load_from(&path);
        assert!(again.statistics);
        assert!(!again.check_updates);

        // And the other way round: updates on, statistics off, and it stays so.
        let chosen = Settings {
            check_updates: true,
            statistics: false,
            ..again
        };
        save_to(&path, &chosen).unwrap();
        assert_eq!(load_from(&path), chosen);
    }

    #[test]
    fn the_installers_statistics_box_is_a_choice_of_its_own() {
        let dir = TempDir::new();
        write_file(&dir.statistics_choice_file(), "off");
        let mut settings = Settings::default();
        apply_choice(&dir, &mut settings);
        let expected = Settings {
            statistics: false,
            ..Settings::default()
        };
        assert_eq!(settings, expected, "updates stay as they were");
        assert_eq!(load_from(&dir.settings_file()), expected);
        assert!(!dir.statistics_choice_file().exists(), "applied once");

        // Both boxes at once, each decided on its own.
        write_file(&dir.update_choice_file(), "off");
        write_file(&dir.statistics_choice_file(), "on");
        apply_choice(&dir, &mut settings);
        assert!(!settings.check_updates);
        assert!(settings.statistics);
        assert_eq!(
            load_from(&dir.settings_file()),
            Settings {
                check_updates: false,
                statistics: true,
                ..Settings::default()
            }
        );
        assert!(!dir.update_choice_file().exists());
        assert!(!dir.statistics_choice_file().exists());
    }

    #[test]
    fn an_unknown_statistics_choice_changes_nothing_and_is_deleted() {
        let dir = TempDir::new();
        write_file(&dir.statistics_choice_file(), "maybe");
        let mut settings = Settings::default();
        apply_choice(&dir, &mut settings);
        assert_eq!(settings, Settings::default());
        assert!(!dir.statistics_choice_file().exists());
        assert!(!dir.settings_file().exists(), "nothing to save");
    }

    /// `packaging/installer.nsi` reads the file line by line, and presets its «Send anonymous
    /// statistics» box from the first line holding exactly one of these texts: off for the first, on
    /// for the second -- and from the updates' box when no line holds either, as a file from
    /// before the setting reads.
    #[test]
    fn a_saved_statistics_choice_is_spelled_the_way_the_installer_looks_for_it() {
        let dir = TempDir::new();
        let path = dir.settings_file();
        let holds = |text: &str| {
            fs::read_to_string(&path)
                .unwrap()
                .lines()
                .any(|line| line.contains(text))
        };
        save_to(&path, &Settings::default()).unwrap();
        assert!(holds(r#""statistics": true"#));
        assert!(!holds(r#""statistics": false"#));
        save_to(
            &path,
            &Settings {
                statistics: false,
                ..Settings::default()
            },
        )
        .unwrap();
        assert!(holds(r#""statistics": false"#));
        assert!(!holds(r#""statistics": true"#));
    }

    /// `peek` on the files of `dir`.
    fn peek_files(dir: &TempDir) -> Option<Settings> {
        peek_from(
            Some(&dir.settings_file()),
            &dir.update_choice_file(),
            &dir.statistics_choice_file(),
        )
    }

    #[test]
    fn a_peek_reads_what_the_next_start_would_have() {
        let dir = TempDir::new();
        assert_eq!(peek_files(&dir), Some(Settings::default()), "nothing saved");

        let saved = Settings {
            statistics: false,
            ui_scale: 1.25,
            ..Settings::default()
        };
        save_to(&dir.settings_file(), &saved).unwrap();
        assert_eq!(peek_files(&dir), Some(saved));

        // The installer's choice, not yet applied by a start, is the later word.
        write_file(&dir.statistics_choice_file(), "on");
        write_file(&dir.update_choice_file(), "off");
        let peeked = peek_files(&dir).unwrap();
        assert!(peeked.statistics);
        assert!(!peeked.check_updates);
        assert_eq!(peeked.ui_scale, 1.25);

        // An old file converts as a load would convert it.
        write_file(
            &dir.settings_file(),
            r#"{"version": 3, "check_updates": false}"#,
        );
        fs::remove_file(dir.statistics_choice_file()).unwrap();
        assert!(!peek_files(&dir).unwrap().statistics);
    }

    #[test]
    fn a_peek_leaves_every_file_as_it_found_it() {
        let dir = TempDir::new();
        write_file(&dir.update_choice_file(), "off");
        write_file(&dir.statistics_choice_file(), "maybe");
        write_file(&dir.settings_file(), r#"{"league": "#);

        // A file that can't be understood says nothing of the player's choice, and isn't moved
        // aside as a load would: the choices stay where they are, too.
        assert_eq!(peek_files(&dir), None);
        assert_eq!(
            fs::read_to_string(dir.settings_file()).unwrap(),
            r#"{"league": "#
        );
        assert!(!dir.settings_file().with_extension("json.bak").exists());
        assert_eq!(fs::read_to_string(dir.update_choice_file()).unwrap(), "off");
        assert_eq!(
            fs::read_to_string(dir.statistics_choice_file()).unwrap(),
            "maybe"
        );

        // A choice that says neither on nor off changes nothing.
        fs::remove_file(dir.settings_file()).unwrap();
        let peeked = peek_files(&dir).unwrap();
        assert!(peeked.statistics);
        assert!(!peeked.check_updates, "the one that is on or off counts");
    }
}
