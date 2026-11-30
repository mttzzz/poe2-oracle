//! Where the app keeps its files, all in `directories`' per-user folders for "poe2-oracle": the
//! settings in the roaming config folder (`%APPDATA%\poe2-oracle\config`), the log, the kept item
//! texts, the last crash, the last update's marker, the XP overlay's tracker it carried over and
//! its level book, the XP overlay's debug snapshots, the sign-in window's browser profile, the
//! installed game data pack, the start markers the service's count reads
//! (`auto_update::start`), the installer's choices of «Обновлять автоматически» and «Отправлять
//! анонимную статистику» and, while statistics are on, the install's id and the numbers not yet
//! sent (`usage`) in the local data folder (`%LOCALAPPDATA%\poe2-oracle\data`), and whatever can
//! be fetched again -- trade catalogs, exchange and poe2scout prices, downloaded updates -- in the
//! local cache folder (`%LOCALAPPDATA%\poe2-oracle\cache`). Without a home folder (never on a real
//! Windows profile) the data and cache fall back to the temp folder, and settings aren't kept.

use std::path::PathBuf;
use std::sync::LazyLock;

use directories::ProjectDirs;

static DIRS: LazyLock<Option<ProjectDirs>> =
    LazyLock::new(|| ProjectDirs::from("", "", "poe2-oracle"));

/// The player's settings.
pub fn settings_file() -> Option<PathBuf> {
    DIRS.as_ref()
        .map(|dirs| dirs.config_dir().join("settings.json"))
}

/// The trade catalogs and the market prices, kept between runs.
pub fn cache_dir() -> PathBuf {
    DIRS.as_ref()
        .map_or_else(temp_fallback, |dirs| dirs.cache_dir().to_path_buf())
}

/// Installers and game data packs the updater downloaded.
pub fn updates_dir() -> PathBuf {
    cache_dir().join("updates")
}

/// What the last update was, from which version to which, and the settings window its restart
/// closed (`update_rules::Marker`), until the next start has said so.
pub fn update_marker_file() -> PathBuf {
    data_dir().join("last-update.json")
}

/// The XP overlay's tracker as an update's restart left it, until the next start has carried on
/// with it (`ui::xp_overlay::carry_over`).
pub fn xp_carry_file() -> PathBuf {
    data_dir().join("xp-carry.json")
}

/// The XP overlay's level book: each character it has seen play, with its level and where its bar
/// stood, for a start or a login to tell which character it is looking at
/// (`xp_tracker::LevelBook`).
pub fn xp_levels_file() -> PathBuf {
    data_dir().join("xp-levels.json")
}

/// The XP bar's pixels behind readings the XP tracker found suspect, while
/// `POE2_ORACLE_XP_DEBUG=1` (`platform::xp_bar::snapshot`).
pub fn xp_debug_dir() -> PathBuf {
    data_dir().join("xp-debug")
}

/// Item texts the parser rejected or couldn't fully read (and every checked text while
/// `POE2_ORACLE_KEEP_ITEM_TEXTS` is set).
pub fn unparsed_dir() -> PathBuf {
    data_dir().join("unparsed")
}

/// The app's logs (`logging`).
pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

/// What the last panic said (`logging`), until a report of it is sent or dismissed (`report`).
pub fn crash_file() -> PathBuf {
    data_dir().join("crash").join("last-crash.txt")
}

/// The sign-in window's browser profiles (`platform::login_window`), each deleted once its
/// browser has exited.
pub fn login_browser_dir() -> PathBuf {
    data_dir().join("login-browser")
}

/// The installed game data pack, and the last one set aside as damaged (`data_pack`).
pub fn data_pack_dir() -> PathBuf {
    data_dir().join("game-data")
}

/// The choice of «Обновлять автоматически» the installer's privacy page left, `on` or `off`, until
/// the next start has applied it to the settings (`settings::apply_installer_choices`). Only an
/// interactive install writes it.
pub fn update_choice_file() -> PathBuf {
    data_dir().join("update-choice")
}

/// The choice of «Отправлять анонимную статистику» the installer's privacy page left, `on` or
/// `off`, until the next start has applied it to the settings
/// (`settings::apply_installer_choices`). Only an interactive install writes it, beside
/// [`update_choice_file`].
pub fn statistics_choice_file() -> PathBuf {
    data_dir().join("statistics-choice")
}

/// This install's id and the day it began (`usage::Install`): made the first time the app runs
/// with statistics on, kept while they are off, and removed only with the data folder.
pub fn install_file() -> PathBuf {
    data_dir().join("install.json")
}

/// The days' numbers the app counts, with what the service was last told of each (`usage::Ledger`):
/// the last week's, while statistics are on; gone once they are turned off.
pub fn usage_file() -> PathBuf {
    data_dir().join("usage.json")
}

/// The local data folder, `%LOCALAPPDATA%\poe2-oracle\data`: what the app keeps between runs and
/// can't fetch again. The start markers (`last-run-version` and `dev`, `auto_update::start`) lie
/// directly in it, beside the last update's, the installer's (`update-choice`,
/// `statistics-choice`) and the usage statistics' (`install.json`, `usage.json`).
pub fn data_dir() -> PathBuf {
    DIRS.as_ref()
        .map_or_else(temp_fallback, |dirs| dirs.data_local_dir().to_path_buf())
}

fn temp_fallback() -> PathBuf {
    std::env::temp_dir().join("poe2-oracle")
}
