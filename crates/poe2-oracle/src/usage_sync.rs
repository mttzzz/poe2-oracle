//! Runs the usage statistics (`crate::usage` has the numbers, the install and the rules): starts
//! counting when the player allows it and stops at once when they don't, ticks the game's minutes,
//! saves the numbers, tells the service -- shortly after the start, every 15 minutes while they
//! change, at the Moscow day's turn and, as far as a couple of seconds allow, at the end -- and
//! tells it, from the uninstaller's copy, that the install is gone.
//!
//! Nothing here runs unless «Отправлять анонимную статистику» is on and the build isn't a
//! developer's. Turning the setting off drops the numbers not yet sent and stops the sender before
//! its next request; turning it on again goes on under the same install id.
//!
//! The service is asked through the updater's HTTP client (`http_clients::Clients::updater`),
//! which keeps to the proxy Windows is set to use as it changes; each request has a time limit of
//! its own. Neither the id nor a number is ever logged: the log goes to the developer in a report.

use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use auto_update::start::{is_dev_build, is_new_install};
use futures::future::{BoxFuture, Either, select};
use gpui::{App, AsyncApp, Entity};
use http_client::HttpClient;
use oracle_protocol::{UNINSTALL_PATH, UsageCount};

use crate::i18n;
use crate::launch::Launch;
use crate::logging;
use crate::paths;
use crate::platform::game_window;
use crate::platform::instance;
use crate::price_check::PriceCheckApp;
use crate::settings;
use crate::ui::xp_overlay;
use crate::usage::{self, Answer, Install, Ledger, Pacer};

/// How often a minute of the game is counted, and the numbers saved.
const TICK: Duration = Duration::from_secs(60);
/// How long the end of the run waits for the service, all reports together: a copy that has quit
/// stays in Task Manager that long at most. Short, since it is best effort: what doesn't go now
/// goes at the next start, from the numbers saved.
const EXIT_LIMIT: Duration = Duration::from_secs(2);
/// Not worth starting a request with less time than this.
const LEAST_REQUEST: Duration = Duration::from_millis(300);
/// How long the uninstaller's copy waits for the service, from its start to its end, whatever
/// happens: the uninstall mustn't hang on a network that doesn't answer.
const UNINSTALL_LIMIT: Duration = Duration::from_secs(5);
/// How much sooner than the wait for a thread's answer a request gives up, so that its own
/// timeout, not the wait, ends a slow one.
const REQUEST_MARGIN: Duration = Duration::from_millis(250);

/// Where counting stands relative to the setting.
struct Statistics {
    dir: std::path::PathBuf,
    /// This is the app's very first run (`auto_update::start::is_new_install`, asked at launch,
    /// before the first connection writes the start marker): an install that has no id yet begins
    /// today, any other on the day its data folder was made.
    new_install: bool,
    /// A developer's build: nothing is counted whatever the setting says.
    dev: bool,
    /// Tells the sender that counting began or ended.
    wake: async_channel::Sender<()>,
    /// The setting as last acted on, `None` before the first look.
    last: std::cell::Cell<Option<bool>>,
}

impl Statistics {
    /// Brings counting in line with the setting `on`, when it differs from what was last acted on:
    /// begins it -- making the install if it has none -- or ends it, dropping the numbers not yet
    /// sent, and wakes the sender either way. Cheap when nothing changed: the app calls it at
    /// every change of its state.
    fn follow(&self, on: bool) {
        if self.last.replace(Some(on)) == Some(on) {
            return;
        }
        if on && !self.dev {
            if !self.begin() {
                return;
            }
        } else if usage::counting() {
            usage::end();
            usage::forget_saved();
            log::info!("usage statistics off: the numbers not yet sent are dropped");
        }
        let _ = self.wake.try_send(());
    }

    /// Starts counting under the install this folder has, or a new one. `false` when the install
    /// can't be kept: counting then waits for the setting to change or the next start, since an id
    /// made anew at every start would count one player many times.
    fn begin(&self) -> bool {
        let made = Install::read_or_create(
            &paths::install_file(),
            usage::unix_now(),
            self.new_install,
            usage::folder_created(&self.dir),
        );
        let install = match made {
            Ok((install, true)) => {
                log::info!(
                    "usage statistics: a new install, begun on {}",
                    install.installed
                );
                install
            }
            Ok((install, false)) => install,
            Err(err) => {
                log::warn!("usage statistics stay off, the install can't be kept: {err:#}");
                return false;
            }
        };
        usage::begin(install, Ledger::load(&paths::usage_file()));
        log::info!("usage statistics on");
        true
    }
}

/// Sets the statistics going, at launch: counts the start (`launch` says whether Windows made it
/// at sign-in) and keeps the app's side of them up -- the minute tick, the sender through `client`
/// (`http_clients::Clients::updater`), the numbers saved when the app quits -- while the setting
/// in `app` allows it, following the setting as it changes. Call once, with the settings final
/// (`settings::apply_installer_choices`).
pub fn init(
    app: &Entity<PriceCheckApp>,
    client: Arc<dyn HttpClient>,
    launch: &Launch,
    cx: &mut App,
) {
    let dir = paths::data_dir();
    let (wake, woken) = async_channel::bounded(1);
    let new_install = is_new_install(&dir, logging::earlier_runs());
    let statistics = Statistics {
        dev: is_dev_build(&dir),
        dir,
        new_install,
        wake,
        last: std::cell::Cell::new(None),
    };
    let on = app.read(cx).settings.statistics;
    if statistics.dev {
        log::info!("usage statistics: a developer's build counts and sends nothing");
    } else if !on {
        // What an earlier time of counting left, before the installer's «off» turned it off.
        usage::forget_saved();
        log::info!("usage statistics off");
    }
    statistics.follow(on);
    if usage::counting() {
        usage::count(UsageCount::Start);
        if launch.autostarted {
            usage::count(UsageCount::StartAutostart);
        }
    }
    cx.observe(app, move |app, cx| {
        statistics.follow(app.read(cx).settings.statistics);
    })
    .detach();
    // What was counted since the last save is saved, within the little time quitting allows.
    cx.on_app_quit(|_| {
        usage::save_if_changed();
        std::future::ready(())
    })
    .detach();
    cx.spawn(async move |cx| tick(cx).await).detach();
    cx.spawn(async move |cx| send(client, woken, cx).await)
        .detach();
}

/// Once a minute: the game's minute, and the XP overlay's if it was on screen in it, and the
/// numbers saved if they changed. The game is running when its window exists, in front or not
/// (`game_window::game_window`).
async fn tick(cx: &mut AsyncApp) {
    loop {
        cx.background_executor().timer(TICK).await;
        if !usage::counting() {
            continue;
        }
        let game = game_window::game_window().is_some();
        let xp_overlay = game && cx.update(|cx| xp_overlay::line_shown(cx));
        usage::tick(game, xp_overlay);
        cx.background_executor()
            .spawn(async { usage::save_if_changed() })
            .await;
    }
}

/// Tells the service the numbers, for as long as the app runs: the first attempt shortly after
/// the start, then every [`usage::INTERVAL`] while a day's numbers changed, sooner when the
/// Moscow day turns, later after a failure ([`Pacer`]). While counting is off it only waits for
/// it to be turned on.
async fn send(client: Arc<dyn HttpClient>, woken: async_channel::Receiver<()>, cx: &mut AsyncApp) {
    let mut pacer = Pacer::new(Instant::now(), usage::FIRST_DELAY);
    let mut day = usage::today();
    // A report has gone through in this run: the next ones are routine, and logged quietly.
    let mut told = false;
    loop {
        if !usage::counting() {
            if woken.recv().await.is_err() {
                return;
            }
            pacer.restart(Instant::now(), usage::FIRST_DELAY);
            day = usage::today();
            continue;
        }
        let wait = pacer.wait(Instant::now()).min(usage::until_day_sent());
        let timer = cx.background_executor().timer(wait);
        match select(pin!(timer), pin!(woken.recv())).await {
            Either::Left(_) => {}
            Either::Right((Err(_), _)) => return,
            // The setting changed: turned on, since an off is caught at the top of the loop.
            Either::Right((Ok(()), _)) => {
                if usage::counting() {
                    pacer.restart(Instant::now(), usage::FIRST_DELAY);
                }
                continue;
            }
        }
        let today = usage::today();
        if today != day {
            // The day turned: the last one's numbers are final, and go now.
            day = today;
            pacer.bring_forward(Instant::now(), Duration::ZERO);
        }
        if !pacer.wait(Instant::now()).is_zero() {
            continue;
        }
        send_pending(&client, &mut pacer, &mut told).await;
    }
}

/// One attempt: every day whose numbers changed since the service took them, oldest first, until
/// one can't be sent now. Stops at once if counting is turned off meanwhile.
async fn send_pending(client: &Arc<dyn HttpClient>, pacer: &mut Pacer, told: &mut bool) {
    let reports = usage::pending(i18n::lang().code());
    if reports.is_empty() {
        pacer.nothing_to_send(Instant::now());
        return;
    }
    let mut taken = 0usize;
    for report in &reports {
        if !usage::counting() {
            return;
        }
        match usage::deliver(client, report).await {
            Answer::Later { retry_after } => {
                let now = Instant::now();
                pacer.failed(now, retry_after);
                log::warn!(
                    "usage: not sent, trying again in {} s",
                    pacer.wait(now).as_secs()
                );
                return;
            }
            answer => {
                usage::answered(report, answer);
                taken += usize::from(answer == Answer::Taken);
            }
        }
    }
    pacer.sent(Instant::now());
    if taken > 0 {
        if std::mem::replace(told, true) {
            log::debug!("usage: {taken} of {} day(s) taken", reports.len());
        } else {
            log::info!("usage: {taken} of {} day(s) taken", reports.len());
        }
    }
}

/// At the end of the run, with the windows gone: tells the service what changed since it last took
/// the numbers -- what the last minutes counted -- within [`EXIT_LIMIT`], from a thread of its own
/// that is waited for no longer. Best effort: it fails quietly, and then the numbers go at the
/// next start, from the file. A report sent twice is harmless: the service keeps the largest of
/// each number.
///
/// Only a copy with something to tell lingers, and it lets go of the session's single copy first
/// (`instance::release`): the player's next launch, a quit and a start right after it, must not
/// be turned away by a process that is only waiting for the network. Nothing is saved after the
/// send: a copy started meanwhile owns the numbers.
pub fn finish(client: &Arc<dyn HttpClient>) {
    let reports = usage::pending(i18n::lang().code());
    if reports.is_empty() {
        return;
    }
    instance::release();
    let deadline = Instant::now() + EXIT_LIMIT;
    let mut taken = 0usize;
    for report in reports {
        let left = deadline.saturating_duration_since(Instant::now());
        if left < LEAST_REQUEST {
            break;
        }
        let client = client.clone();
        let answer = blocking(left, move |limit| {
            Box::pin(async move { usage::deliver_within(&client, &report, limit).await })
        });
        match answer {
            Answer::Later { .. } => break,
            answer => taken += usize::from(answer == Answer::Taken),
        }
    }
    log::info!("usage: {taken} day(s) told at the end");
}

/// The uninstaller's copy (`--uninstalled`, `launch::UNINSTALLED_ARG`): tells the service the install
/// is gone, within [`UNINSTALL_LIMIT`] whatever happens, and returns -- the caller exits. It says
/// nothing unless the settings -- read as the next start would have them, changing nothing -- have
/// statistics on, the install has its id and the build isn't a developer's
/// (`usage::uninstall_report`). Where the settings can't be read, the player's choice isn't known:
/// nothing is said.
pub fn uninstalled(client: &Arc<dyn HttpClient>) {
    let statistics = settings::peek().is_some_and(|settings| settings.statistics);
    let install = Install::read(&paths::install_file());
    let Some(report) = usage::uninstall_report(
        statistics,
        install.as_ref(),
        is_dev_build(&paths::data_dir()),
        env!("CARGO_PKG_VERSION"),
    ) else {
        return;
    };
    if report.check().is_err() {
        return;
    }
    let Ok(body) = serde_json::to_vec(&report) else {
        return;
    };
    let (client, id) = (client.clone(), report.install);
    blocking(UNINSTALL_LIMIT, move |limit| {
        Box::pin(async move { usage::post(&client, UNINSTALL_PATH, body, limit, &id).await })
    });
}

/// What `request` -- given the time its HTTP request may take -- answers, run on a thread of its
/// own and waited for no longer than `limit` in all, whatever the network does: after it, the
/// caller goes on, and the thread, if still at it, goes with the process.
fn blocking(
    limit: Duration,
    request: impl FnOnce(Duration) -> BoxFuture<'static, Answer> + Send + 'static,
) -> Answer {
    let (answered, answers) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("usage-request".to_owned())
        .spawn(move || {
            let answer = block_on(request(limit.saturating_sub(REQUEST_MARGIN)));
            let _ = answered.send(answer);
        });
    if let Err(err) = spawned {
        log::warn!("usage: no thread for the request: {err}");
        return Answer::Later { retry_after: None };
    }
    answers
        .recv_timeout(limit)
        .unwrap_or(Answer::Later { retry_after: None })
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    futures::executor::block_on(future)
}
