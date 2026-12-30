// The PoE2 Oracle application: `main.rs` runs `app::run`.

pub mod bound_input;
pub mod brand;
pub mod changelog;
pub mod check_profile;
pub mod craft_link;
pub mod data_pack;
pub mod gem_prices;
pub mod http_clients;
pub mod i18n;
pub mod item_refs;
pub mod launch;
pub mod league_chip;
pub mod league_lookup;
pub mod lighter_note;
pub mod listing_match;
pub mod overlay_layout;
pub mod paths;
pub mod plate_art;
pub mod platform;
pub mod presence;
pub mod quick_action;
pub mod relative_time;
pub mod results_sort;
pub mod roll_slider;
pub mod rune_book;
pub mod rune_prices;
pub mod session;
pub mod settings;
pub mod text_area;
pub mod tour;
// How a price check spends the trade API's request limits: plain rules, so their tests run
// everywhere; the requests themselves go out from `price_check`, Windows-only.
pub mod trade_budget;
// Which unique an unidentified unique is, by its art: pure, so its tests run everywhere.
pub mod unique_art;
pub mod update_rules;
// The usage statistics' numbers, install file and schedule: plain data and file I/O, so their
// tests run everywhere; what runs them (`usage_sync`) is Windows-only.
pub mod usage;
pub mod xp_tracker;
// The windows' look: its palette and the ornaments' pixels build everywhere, for their tests and
// `examples/ornaments.rs`; the windows themselves only on Windows (`ui/mod.rs`).
pub mod ui;
// The app side of reporting, whose rules its tests check on every target; only Windows sends.
#[cfg(any(target_os = "windows", test))]
pub mod report;
// Windows-only, like `platform`'s own native submodules: they transitively depend on
// `platform::{game_config, synth_input, clipboard_poll}`, which only exist on that target (see
// `platform/mod.rs`). Gating here keeps `cargo build`/`clippy`/`test -p poe2-oracle --lib`
// resolving cleanly on this project's native (Linux) CI pass -- only the windows-gnu cross
// passes ever compile these.
#[cfg(target_os = "windows")]
pub mod app;
#[cfg(target_os = "windows")]
pub mod diagnostics;
#[cfg(target_os = "windows")]
pub mod game_chat;
#[cfg(target_os = "windows")]
pub mod logging;
#[cfg(target_os = "windows")]
pub mod login;
#[cfg(target_os = "windows")]
pub mod price_check;
#[cfg(target_os = "windows")]
pub mod screen_watch;
#[cfg(target_os = "windows")]
pub mod updates;
#[cfg(target_os = "windows")]
pub mod usage_sync;
// The developer's stand-in item: test builds only (`--features stand-in`), never a release.
#[cfg(all(target_os = "windows", feature = "stand-in"))]
pub mod stand_in;
