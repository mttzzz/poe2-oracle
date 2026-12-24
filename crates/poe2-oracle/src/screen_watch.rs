//! The app's one watcher of the game's screen (`platform::lip_watch`), shared by what follows it:
//! the XP overlay's plates, set on the HUD's rails, and the prices beside a remnant's book. One,
//! because Windows lets a program duplicate a monitor only once at a time.
//!
//! It's opened with the first of them and stays for the run; each says what it wants looked at,
//! and takes what the looks saw as [`Looks`]. With nothing wanted, or the game not in front, the
//! watcher sleeps.

use anyhow::Result;
use gpui::{App, AppContext as _, Entity, EventEmitter};

use crate::overlay_layout::PhysicalRect;
use crate::platform::game_window;
use crate::platform::lip_watch::{LipReport, LipWatch};

pub struct ScreenWatch {
    watch: LipWatch,
}

/// What the watcher reported since the last ones, oldest first: reports that came while the UI
/// thread was busy go out together, for the plates to be brought in line with the latest once.
pub struct Looks(pub Vec<LipReport>);

impl EventEmitter<Looks> for ScreenWatch {}

impl ScreenWatch {
    /// Starts the watcher, wanting nothing yet.
    pub fn open(cx: &mut App) -> Result<Entity<ScreenWatch>> {
        let (watch, reports) = LipWatch::start()?;
        let screen = cx.new(|_| ScreenWatch { watch });
        let weak = screen.downgrade();
        cx.spawn(async move |cx| {
            while let Ok(report) = reports.recv().await {
                let Some(screen) = weak.upgrade() else {
                    return;
                };
                let mut looks = vec![report];
                while let Ok(later) = reports.try_recv() {
                    looks.push(later);
                }
                log::debug!("lip watch: {looks:?}");
                screen.update(cx, |_, cx| cx.emit(Looks(looks)));
            }
        })
        .detach();
        // The watcher watches only while the game is in front: it's told of each new foreground
        // window, and polls for none.
        match game_window::watch_foreground() {
            Ok(changes) => {
                let weak = screen.downgrade();
                cx.spawn(async move |cx| {
                    while let Ok(foreground) = changes.recv().await {
                        let Some(screen) = weak.upgrade() else {
                            return;
                        };
                        screen.read_with(cx, |screen, _| screen.watch.foreground(foreground));
                    }
                })
                .detach();
            }
            Err(err) => log::warn!("{err:#}"),
        }
        Ok(screen)
    }

    /// Has the HUD's rails watched, and the experience bar read, of a game whose client area is
    /// `game`; `None` for no more.
    pub fn watch_rails(&self, game: Option<PhysicalRect>) {
        self.watch.watch(game);
    }

    /// Whether to look for the Runeshape Combinations book, and read it while it's open.
    pub fn watch_book(&self, wanted: bool) {
        self.watch.watch_book(wanted);
    }

    /// The bar's latest reading: see [`LipWatch::fill`].
    pub fn fill(&self) -> Option<f64> {
        self.watch.fill()
    }
}
