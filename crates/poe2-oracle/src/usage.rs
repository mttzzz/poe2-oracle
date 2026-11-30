//! Usage statistics, the app's side of oracle-protocol's "Usage statistics": what is counted, where
//! the numbers wait until the service has them, and what is told. The part that runs -- the
//! minute tick, the sender's loop, the uninstaller's word -- is `usage_sync`, Windows-only;
//! everything here is plain data, file I/O and requests through whatever HTTP client it is handed
//! (the tests hand it one that answers as told), so it builds and is tested on every target.
//!
//! Nothing is counted, made or sent unless the player has «Отправлять анонимную статистику» on
//! ([`Settings::statistics`](crate::settings::Settings::statistics)) and the build isn't a
//! developer's (`auto_update::start::is_dev_build`). With both, two small files lie in the data
//! folder (`paths::data_dir`, `%LOCALAPPDATA%\poe2-oracle\data`):
//!
//! - `install.json`, the install ([`Install`]): `{"id": "<random UUID>", "installed": "2026-11-30"}`.
//!   The id is made the first time the app runs with statistics on, and names no person, account
//!   or PC: a new id is a new install. It is kept while statistics are off, so that turning them
//!   on again goes on under the same id, and removed only with the data folder (the uninstaller's
//!   «Settings and cache»). `installed` is the Moscow day ([`Day`]) of the install's first start,
//!   or, for an install that ran before it had an id, of its data folder's creation.
//! - `usage.json`, the numbers ([`Ledger`]): for each of the last [`USAGE_LATE_DAYS`]` + 1` Moscow
//!   days the app has counted anything on, the minutes the app ran while the game ran, the counts
//!   by [`UsageCount::name`], and `sent`, the numbers the service last took for that day. It is
//!   written at most about once a minute, so a crash loses a minute of numbers at worst, and
//!   deleted when statistics are turned off.
//!
//! A day's numbers only grow. A report ([`UsageReport`]) tells a day's totals so far, so that
//! sending a day again is harmless -- the service keeps the largest of each number it is told --
//! and a day is sent again whenever its numbers differ from what the service last took
//! ([`Ledger::pending`]). What the service answers decides what becomes of it ([`answer`]):
//! taken, refused for good, or to be tried later ([`Pacer`]).
//!
//! Counting needs no handle: [`count`] and its neighbours work on one process-wide recorder, like
//! `log`, so that a link press, a hotkey and a tour's last stop each call one function wherever
//! they are.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use futures::AsyncReadExt as _;
use http_client::http::header::{CONTENT_TYPE, RETRY_AFTER};
use http_client::{AsyncBody, HttpClient, HttpRequestExt as _, RedirectPolicy};
use oracle_protocol::{
    Day, MAX_COUNT, MAX_GAME_MINUTES, USAGE_LATE_DAYS, USAGE_PATH, UninstallReport, UsageCount,
    UsageReport, is_install_id,
};
use serde::{Deserialize, Serialize};

use crate::paths;

/// How long after the app starts, or after statistics are turned on, the first report may go:
/// the catalogs are loading, and what the app has counted by then is the start.
pub const FIRST_DELAY: Duration = Duration::from_secs(30);
/// How often the numbers go while they keep changing.
pub const INTERVAL: Duration = Duration::from_secs(15 * 60);
/// How long one report may take, from the request's start to the end of the answer.
pub const REQUEST_LIMIT: Duration = Duration::from_secs(20);
/// The wait after a first failure; each failure in a row doubles it, up to [`INTERVAL`].
const BACKOFF_FIRST: Duration = Duration::from_secs(60);
/// The longest `Retry-After` heeded: a bogus one -- a proxy's, a service gone wrong -- must not
/// keep the numbers from the service for the rest of the run.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// The most of an answer's body read, to say in the log why the service said no.
const MAX_SAID_BYTES: u64 = 512;

// --- The install --------------------------------------------------------------------------------

/// The install's identity: a random id, and the day it began. See the module doc.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Install {
    /// A version 4 UUID in lowercase hyphenated form ([`is_install_id`]).
    pub id: String,
    /// The Moscow day the install began ([`installed_day`]).
    pub installed: Day,
}

impl Install {
    /// The install saved at `path`; `None` when there is none, or it can't be read, or its id is
    /// not one -- then the caller makes a new one.
    pub fn read(path: &Path) -> Option<Install> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
            Err(err) => {
                log::warn!("reading {} failed: {err}", path.display());
                return None;
            }
        };
        match serde_json::from_slice::<Install>(&bytes) {
            Ok(install) if is_install_id(&install.id) => Some(install),
            Ok(_) => {
                log::warn!("{} holds no install id: making a new one", path.display());
                None
            }
            Err(err) => {
                log::warn!(
                    "{} is unusable ({err}): making a new install",
                    path.display()
                );
                None
            }
        }
    }

    /// A new install with `id`, begun on `installed`, saved at `path` for [`Install::read`] to
    /// find. An install that can't be kept is no install: a new id at every start would count one
    /// player many times, so the caller counts nothing.
    pub fn create(path: &Path, id: String, installed: Day) -> Result<Install> {
        let install = Install { id, installed };
        let body = serde_json::to_vec_pretty(&install).context("serializing the install")?;
        write_atomically(path, &body)?;
        Ok(install)
    }

    /// The install saved at `file`, or, when there is none, a new one made and saved there under
    /// a [`new_id`], begun on the day [`installed_day`] gives for `now`, `new_install` and
    /// `folder_created`. Also says whether it was made now. Statistics turned off and on again
    /// find the file and go on under the same id.
    pub fn read_or_create(
        file: &Path,
        now: i64,
        new_install: bool,
        folder_created: Option<i64>,
    ) -> Result<(Install, bool)> {
        if let Some(install) = Install::read(file) {
            return Ok((install, false));
        }
        let installed = installed_day(now, new_install, folder_created);
        Install::create(file, new_id(), installed).map(|install| (install, true))
    }
}

/// A new install's id: a random version 4 UUID.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().hyphenated().to_string()
}

/// The Moscow day a new [`Install`] begins on, at `now` (Unix seconds). The first start of an
/// install -- `new_install`: the app has no earlier run -- begins it that very day. An install that
/// ran before it had an id began when its data folder was made, `folder_created` (Unix seconds):
/// the first the app wrote there. Where Windows can't say, or says a day in the future (a clock set
/// back), it is today: an install can't begin after the days it reports.
pub fn installed_day(now: i64, new_install: bool, folder_created: Option<i64>) -> Day {
    let today = Day::of(now);
    match folder_created {
        Some(created) if !new_install => Day::of(created).min(today),
        _ => today,
    }
}

/// When the data folder was made, in Unix seconds: its creation time, which NTFS keeps. `None`
/// where the system can't say.
pub fn folder_created(dir: &Path) -> Option<i64> {
    let created = fs::metadata(dir).and_then(|meta| meta.created()).ok()?;
    let since = created.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

// --- The numbers --------------------------------------------------------------------------------

/// What the app counted in a day, and what the service was told of it.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Eq, Debug)]
pub struct Numbers {
    /// Minutes the app ran while the game ran (`UsageReport::game_minutes`).
    #[serde(default)]
    pub game_minutes: u32,
    /// By [`UsageCount::name`]; a count of none is not there.
    #[serde(default)]
    pub counts: BTreeMap<String, u32>,
}

impl Numbers {
    /// Whether there is nothing to tell.
    fn is_empty(&self) -> bool {
        self.game_minutes == 0 && self.counts.values().all(|&number| number == 0)
    }
}

/// One day of the [`Ledger`]: its numbers so far, and those the service last took.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Eq, Debug)]
pub struct DayUsage {
    #[serde(default)]
    pub game_minutes: u32,
    #[serde(default)]
    pub counts: BTreeMap<String, u32>,
    /// The numbers of the last report of this day the service took -- or refused for good, which
    /// is not sent again either. `None` until one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<Numbers>,
}

impl DayUsage {
    /// The numbers so far.
    fn numbers(&self) -> Numbers {
        Numbers {
            game_minutes: self.game_minutes,
            counts: self.counts.clone(),
        }
    }
}

/// The days' numbers, by Moscow day: `usage.json` is its JSON, `{"days": {"2026-11-30": {...}}}`.
/// Only the last [`USAGE_LATE_DAYS`]` + 1` days are kept -- the service takes no older ones -- and
/// none after today.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Eq, Debug)]
pub struct Ledger {
    #[serde(default)]
    pub days: BTreeMap<Day, DayUsage>,
}

impl Ledger {
    /// A ledger with no days.
    pub const fn new() -> Ledger {
        Ledger {
            days: BTreeMap::new(),
        }
    }

    /// The ledger saved at `path`: empty when there is none, or it can't be read -- numbers are
    /// worth less than the player's patience with an error.
    pub fn load(path: &Path) -> Ledger {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                log::warn!(
                    "{} is unusable ({err}): counting the days anew",
                    path.display()
                );
                Ledger::new()
            }),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ledger::new(),
            Err(err) => {
                log::warn!("reading {} failed: {err}", path.display());
                Ledger::new()
            }
        }
    }

    /// Writes the ledger for [`Ledger::load`] to find: into a temporary file, flushed to disk,
    /// then renamed over the old one, so a crash mid-save leaves the last numbers, never half.
    pub fn save(&self, path: &Path) -> Result<()> {
        let body = serde_json::to_vec_pretty(self).context("serializing the numbers")?;
        write_atomically(path, &body)
    }

    /// Drops what the service no longer takes -- days more than [`USAGE_LATE_DAYS`] before `today`
    /// -- and what can't be: days after it, which only a clock set back leaves.
    fn keep(&mut self, today: Day) {
        let oldest = today.minus(USAGE_LATE_DAYS);
        self.days.retain(|&day, _| oldest <= day && day <= today);
    }

    /// `by` more of `count` on `today`, never past [`MAX_COUNT`], which the service refuses to
    /// read beyond.
    pub fn add(&mut self, today: Day, count: UsageCount, by: u32) {
        if by == 0 {
            return;
        }
        self.keep(today);
        let counts = &mut self.days.entry(today).or_default().counts;
        let number = counts.entry(count.name().to_owned()).or_insert(0);
        *number = number.saturating_add(by).min(MAX_COUNT);
    }

    /// One more minute of the game running on `today`, and, if the XP overlay was shown in it, of
    /// [`UsageCount::XpOverlayMinutes`], which are a part of the game's. A day holds
    /// [`MAX_GAME_MINUTES`] at most.
    pub fn game_minute(&mut self, today: Day, xp_overlay: bool) {
        self.keep(today);
        let usage = self.days.entry(today).or_default();
        usage.game_minutes = usage.game_minutes.saturating_add(1).min(MAX_GAME_MINUTES);
        if xp_overlay {
            let minutes = usage.game_minutes;
            let shown = usage
                .counts
                .entry(UsageCount::XpOverlayMinutes.name().to_owned())
                .or_insert(0);
            *shown = shown.saturating_add(1).min(minutes);
        }
    }

    /// The reports to send: one for each day whose numbers differ from what the service last
    /// took, oldest first, each telling the day's totals so far. `install` is the install they
    /// come from; `version` the app's, `lang` the interface language, `en` or `ru`. A day with
    /// nothing counted says nothing.
    pub fn pending(&self, install: &Install, version: &str, lang: &str) -> Vec<UsageReport> {
        self.days
            .iter()
            .filter_map(|(&day, usage)| {
                let numbers = usage.numbers();
                if numbers.is_empty() || usage.sent.as_ref() == Some(&numbers) {
                    return None;
                }
                Some(UsageReport {
                    install: install.id.clone(),
                    // A clock set back may put today before the day the install began.
                    installed: install.installed.min(day),
                    day,
                    version: version.to_owned(),
                    lang: lang.to_owned(),
                    game_minutes: numbers.game_minutes,
                    counts: numbers.counts,
                })
            })
            .collect()
    }

    /// The service took `report`, or refused it for good: its day is told or dropped as it was
    /// -- what the day has counted since is still to be sent.
    fn settle(&mut self, report: &UsageReport) {
        if let Some(usage) = self.days.get_mut(&report.day) {
            usage.sent = Some(Numbers {
                game_minutes: report.game_minutes,
                counts: report.counts.clone(),
            });
        }
    }
}

/// Writes `body` at `path` for a reader to find whole: into a temporary file beside it, flushed
/// to disk, then renamed over the old one.
fn write_atomically(path: &Path, body: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .with_context(|| format!("{} has no parent directory", path.display()))?;
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let temp = path.with_extension("json.tmp");
    let mut file = File::create(&temp).with_context(|| format!("creating {}", temp.display()))?;
    file.write_all(body)
        .and_then(|()| file.sync_all())
        .with_context(|| format!("writing {}", temp.display()))?;
    // Windows can't rename a file that is still open.
    drop(file);
    fs::rename(&temp, path).with_context(|| format!("replacing {}", path.display()))
}

// --- What the service answers -------------------------------------------------------------------

/// What became of one report, by what the service answered ([`answer`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The service took the numbers.
    Taken,
    /// The service refuses the report, and always will: a rule of [`UsageReport::check`] it
    /// breaks, or a day it no longer takes. Not sent again as it is.
    Refused,
    /// The report didn't get there, or the service couldn't take it now: tried again later, after
    /// at least `retry_after` if it said so.
    Later { retry_after: Option<Duration> },
}

/// What the service's answer -- its `status` and its `Retry-After`, in seconds -- says of a report.
/// Any 2xx is a yes (it sends 204); 400, and 413 for a body too large, are a no for good; the
/// rest -- 429 with its `Retry-After`, a 5xx, a redirect a proxy answered, a 404 from a service not
/// yet updated -- is a later.
pub fn answer(status: u16, retry_after: Option<&str>) -> Answer {
    match status {
        200..=299 => Answer::Taken,
        400 | 413 => Answer::Refused,
        _ => Answer::Later {
            retry_after: retry_after
                .and_then(|seconds| seconds.trim().parse::<u64>().ok())
                .map(Duration::from_secs),
        },
    }
}

/// POSTs `body`, JSON, to `path` of the service through `client` and says what became of it
/// ([`answer`]). No redirect is followed, and no cookie or header of the player's goes with it: the
/// request is the body, a content type and the client's own User-Agent. It takes at most `limit`
/// from the request's start to the end of the answer. Only the service's answer is logged -- its
/// first bytes, to say why it refused -- never what was sent, and `install`, the install's id,
/// not even if the service were to repeat it.
pub async fn post(
    client: &Arc<dyn HttpClient>,
    path: &str,
    body: Vec<u8>,
    limit: Duration,
    install: &str,
) -> Answer {
    let later = Answer::Later { retry_after: None };
    let request = match http_client::Request::post(oracle_protocol::url(path))
        .header(CONTENT_TYPE, "application/json")
        .follow_redirects(RedirectPolicy::NoFollow)
        .timeout(limit)
        .body(AsyncBody::from(body))
    {
        Ok(request) => request,
        Err(err) => {
            log::warn!("usage: a request to {path} couldn't be made: {err}");
            return later;
        }
    };
    let mut response = match client.send(request).await {
        Ok(response) => response,
        Err(err) => {
            log::warn!("usage: {path} wasn't reached: {err:#}");
            return later;
        }
    };
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let answer = answer(status, retry_after.as_deref());
    if answer != Answer::Taken {
        let mut said = Vec::new();
        if let Err(err) = response
            .body_mut()
            .take(MAX_SAID_BYTES)
            .read_to_end(&mut said)
            .await
        {
            log::debug!("usage: reading the service's answer failed: {err}");
        }
        let said = String::from_utf8_lossy(&said);
        let said = if install.is_empty() {
            said.into_owned()
        } else {
            said.replace(install, "(the id)")
        };
        log::warn!(
            "usage: {path} answered {status} ({answer:?}): {}",
            said.trim()
        );
    }
    answer
}

/// Sends `report` ([`post`], to [`USAGE_PATH`], within [`REQUEST_LIMIT`]) -- unless it breaks a rule
/// the service checks ([`UsageReport::check`]), which would only earn a 400: then it is refused
/// here, and the problem logged.
pub async fn deliver(client: &Arc<dyn HttpClient>, report: &UsageReport) -> Answer {
    deliver_within(client, report, REQUEST_LIMIT).await
}

/// [`deliver`] with the time `limit` to do it in.
pub async fn deliver_within(
    client: &Arc<dyn HttpClient>,
    report: &UsageReport,
    limit: Duration,
) -> Answer {
    if let Err(problem) = report.check() {
        log::warn!(
            "usage: the report of {} breaks a rule ({problem:?}), dropped",
            report.day
        );
        return Answer::Refused;
    }
    match serde_json::to_vec(report) {
        Ok(body) => post(client, USAGE_PATH, body, limit, &report.install).await,
        Err(err) => {
            log::warn!(
                "usage: serializing the report of {} failed: {err}",
                report.day
            );
            Answer::Refused
        }
    }
}

/// When the next report may go: [`FIRST_DELAY`] after the start, [`INTERVAL`] after one that got
/// through or one that had nothing to tell, a backoff after a failure -- 1 min, doubling for each
/// failure in a row up to [`INTERVAL`], and at least what `Retry-After` said, up to an hour -- and
/// at once, spread over a minute, once the Moscow day turns.
///
/// It takes the time as an argument, so that its rules are tested without waiting for them.
#[derive(Debug, Clone)]
pub struct Pacer {
    /// The next attempt.
    next: Instant,
    /// Not before this, whatever else asks: the end of the last failure's wait.
    blocked_until: Instant,
    /// The failures in a row.
    failures: u32,
}

impl Pacer {
    /// A pacer at `now`, the first attempt `first` away.
    pub fn new(now: Instant, first: Duration) -> Pacer {
        Pacer {
            next: now + first,
            blocked_until: now,
            failures: 0,
        }
    }

    /// How long from `now` until the next attempt; none if it is due.
    pub fn wait(&self, now: Instant) -> Duration {
        self.next.saturating_duration_since(now)
    }

    /// Statistics were turned on again: the next attempt is `first` away, unless a failure's wait
    /// still holds it.
    pub fn restart(&mut self, now: Instant, first: Duration) {
        self.next = (now + first).max(self.blocked_until);
    }

    /// Something asks for an attempt `after` from `now`, the day's turn say: sooner than the one
    /// planned, never sooner than a failure's wait allows.
    pub fn bring_forward(&mut self, now: Instant, after: Duration) {
        self.next = (now + after).min(self.next).max(self.blocked_until);
    }

    /// Every report went through: the next attempt is [`INTERVAL`] away.
    pub fn sent(&mut self, now: Instant) {
        self.failures = 0;
        self.blocked_until = now;
        self.next = now + INTERVAL;
    }

    /// There was nothing to send: the next look is [`INTERVAL`] away.
    pub fn nothing_to_send(&mut self, now: Instant) {
        self.next = now + INTERVAL;
    }

    /// A report didn't get through, and the service may have asked for `retry_after`: the next
    /// attempt waits as long as the backoff, or the service's request up to an hour, says.
    pub fn failed(&mut self, now: Instant, retry_after: Option<Duration>) {
        self.failures = self.failures.saturating_add(1);
        let doublings = (self.failures - 1).min(16);
        let backoff = BACKOFF_FIRST.saturating_mul(1 << doublings).min(INTERVAL);
        let asked = retry_after.unwrap_or_default().min(MAX_RETRY_AFTER);
        self.blocked_until = now + backoff.max(asked);
        self.next = self.blocked_until;
    }
}

/// Seconds from `now` (Unix seconds) to the Moscow midnight that ends its day: when the day's
/// numbers are final and go at once.
pub fn until_day_turn(now: i64) -> Duration {
    Duration::from_secs(u64::try_from(Day::of(now).end() - now).unwrap_or(0))
}

/// How long after the day turns this install waits to send it: under a minute, from the id, so
/// that the installs awake at Moscow's midnight don't all ask in the same second. Stable for an
/// install, and none for an id that is no id.
pub fn day_turn_spread(install_id: &str) -> Duration {
    let first = install_id.get(..8).unwrap_or_default();
    Duration::from_secs(u64::from(u32::from_str_radix(first, 16).unwrap_or(0) % 60))
}

// --- The uninstaller ----------------------------------------------------------------------------

/// What the uninstaller tells the service, if anything: the install is gone. Only while the
/// player has `statistics` on, the install has its id and the build isn't a developer's (`dev`) --
/// the same rules as for the numbers, so that a player who turned them off, or who never had an
/// id, is never named. `version` is the version that was installed.
pub fn uninstall_report(
    statistics: bool,
    install: Option<&Install>,
    dev: bool,
    version: &str,
) -> Option<UninstallReport> {
    if !statistics || dev {
        return None;
    }
    let install = install?;
    Some(UninstallReport {
        install: install.id.clone(),
        installed: install.installed,
        version: version.to_owned(),
    })
}

// --- The recorder -------------------------------------------------------------------------------

/// What counting keeps while it is on: the install, the numbers, and whether they changed since
/// they were written.
struct Recorder {
    /// `None` while statistics are off, the build is a developer's or the install couldn't be
    /// kept: then nothing is counted.
    install: Option<Install>,
    ledger: Ledger,
    dirty: bool,
}

impl Recorder {
    const fn new() -> Recorder {
        Recorder {
            install: None,
            ledger: Ledger::new(),
            dirty: false,
        }
    }

    fn count(&mut self, count: UsageCount, today: Day) {
        if self.install.is_some() {
            self.ledger.add(today, count, 1);
            self.dirty = true;
        }
    }

    fn tick(&mut self, game: bool, xp_overlay: bool, today: Day) {
        if self.install.is_some() && game {
            self.ledger.game_minute(today, xp_overlay);
            self.dirty = true;
        }
    }

    fn pending(&self, version: &str, lang: &str) -> Vec<UsageReport> {
        self.install
            .as_ref()
            .map(|install| self.ledger.pending(install, version, lang))
            .unwrap_or_default()
    }

    /// The service's `answer` to `report`: a yes, or a no for good, makes its day as told; a later
    /// leaves it as it was, to be sent again.
    fn answered(&mut self, report: &UsageReport, answer: Answer) {
        if self.install.is_some() && matches!(answer, Answer::Taken | Answer::Refused) {
            self.ledger.settle(report);
            self.dirty = true;
        }
    }
}

/// The process's recorder.
static RECORDER: Mutex<Recorder> = Mutex::new(Recorder::new());
/// Held while the numbers are written: one writer at a time, each taking its snapshot only once it
/// holds this, so that the last write is the newest snapshot.
static SAVING: Mutex<()> = Mutex::new(());

fn recorder() -> MutexGuard<'static, Recorder> {
    RECORDER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The moment, in Unix seconds.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// The Moscow day it is.
pub fn today() -> Day {
    Day::of(unix_now())
}

/// How long from now until this install sends the day that is ending: the day's turn, and this
/// install's spread of it ([`day_turn_spread`]).
pub fn until_day_sent() -> Duration {
    let spread = recorder()
        .install
        .as_ref()
        .map_or(Duration::ZERO, |install| day_turn_spread(&install.id));
    until_day_turn(unix_now()) + spread
}

/// Starts counting for `install`, on top of the `ledger` it left.
pub fn begin(install: Install, ledger: Ledger) {
    *recorder() = Recorder {
        install: Some(install),
        ledger,
        dirty: false,
    };
}

/// Stops counting and forgets the numbers: what hasn't gone to the service stays with the player
/// who turned statistics off. [`forget_saved`] deletes the file.
pub fn end() {
    *recorder() = Recorder::new();
}

/// Whether anything is being counted.
pub fn counting() -> bool {
    recorder().install.is_some()
}

/// One more of `count`, today -- when counting. Call it where the action really happens.
pub fn count(count: UsageCount) {
    recorder().count(count, today());
}

/// A minute went by: if the `game` was running, it is one more minute of today's, and of the XP
/// overlay's if it was shown (`xp_overlay`).
pub fn tick(game: bool, xp_overlay: bool) {
    recorder().tick(game, xp_overlay, today());
}

/// The reports to send now ([`Ledger::pending`]); none while nothing is counted. `lang` is the
/// interface language, `en` or `ru`.
pub fn pending(lang: &str) -> Vec<UsageReport> {
    recorder().pending(env!("CARGO_PKG_VERSION"), lang)
}

/// The service's `answer` to `report` ([`Recorder::answered`]): taken or refused, its day is as
/// told from now on; a later leaves it pending.
pub fn answered(report: &UsageReport, answer: Answer) {
    recorder().answered(report, answer);
}

/// Writes the numbers if they changed since the last write. Blocking file I/O: call it off the UI
/// thread, about once a minute.
pub fn save_if_changed() {
    let _writing = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    let snapshot = {
        let mut recorder = recorder();
        if !recorder.dirty || recorder.install.is_none() {
            return;
        }
        recorder.dirty = false;
        recorder.ledger.clone()
    };
    let path = paths::usage_file();
    if let Err(err) = snapshot.save(&path) {
        log::warn!("saving the usage numbers failed: {err:#}");
        recorder().dirty = true;
    }
}

/// Deletes the saved numbers, after the last write.
pub fn forget_saved() {
    let _writing = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    remove_numbers(&paths::usage_file());
}

/// Deletes the numbers saved at `path`, and the temporary file a save was in the middle of. What
/// isn't there is no trouble.
fn remove_numbers(path: &Path) {
    for file in [path.with_extension("json.tmp"), path.to_path_buf()] {
        if let Err(err) = fs::remove_file(&file)
            && err.kind() != io::ErrorKind::NotFound
        {
            log::warn!("deleting {} failed: {err}", file.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use oracle_protocol::UsageProblem;

    use super::*;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// A fresh directory under the system temp dir, removed on drop: this crate has no `tempfile`
    /// dependency, the same hand-rolled scheme as `settings`' tests.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> TempDir {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            TempDir(
                std::env::temp_dir()
                    .join(format!("poe2-oracle-usage-test-{}-{n}", std::process::id())),
            )
        }

        /// Nested, so saving also has to create the directory.
        fn install_file(&self) -> PathBuf {
            self.0.join("data").join("install.json")
        }

        fn usage_file(&self) -> PathBuf {
            self.0.join("data").join("usage.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const ID: &str = "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f";

    fn day(text: &str) -> Day {
        Day::parse(text).unwrap()
    }

    fn install(installed: &str) -> Install {
        Install {
            id: ID.to_owned(),
            installed: day(installed),
        }
    }

    /// A Unix second inside the Moscow day `text`, at noon there (09:00 UTC).
    fn noon(text: &str) -> i64 {
        day(text).start() + 12 * 3600
    }

    fn count_of(ledger: &Ledger, on: &str, count: UsageCount) -> u32 {
        ledger
            .days
            .get(&day(on))
            .and_then(|usage| usage.counts.get(count.name()))
            .copied()
            .unwrap_or(0)
    }

    // --- The install ---

    #[test]
    fn a_new_install_begins_on_the_day_of_its_first_start() {
        let now = noon("2026-12-04");
        // Whatever its folder says: the folder was made a moment ago, by this very start.
        assert_eq!(installed_day(now, true, None), day("2026-12-04"));
        assert_eq!(
            installed_day(now, true, Some(noon("2026-12-01"))),
            day("2026-12-04")
        );
    }

    #[test]
    fn an_install_that_ran_before_it_had_an_id_began_when_its_folder_was_made() {
        let now = noon("2026-12-04");
        assert_eq!(
            installed_day(now, false, Some(noon("2026-09-22"))),
            day("2026-09-22")
        );
        // Moscow's day: 22:00 UTC on the 21st is already the 22nd there.
        let late = day("2026-09-22").start() + 60;
        assert_eq!(late.rem_euclid(Day::SECS), 21 * 3600 + 60);
        assert_eq!(installed_day(now, false, Some(late)), day("2026-09-22"));
    }

    #[test]
    fn an_install_never_begins_after_today() {
        let now = noon("2026-12-04");
        // Windows can't say when the folder was made, or a clock was set back since.
        assert_eq!(installed_day(now, false, None), day("2026-12-04"));
        assert_eq!(
            installed_day(now, false, Some(noon("2027-03-01"))),
            day("2026-12-04")
        );
    }

    #[test]
    fn a_folders_creation_time_is_read_from_the_file_system() {
        let dir = TempDir::new();
        fs::create_dir_all(&dir.0).unwrap();
        // Not every file system keeps a creation time; one that does can't have made the folder in
        // the future.
        if let Some(created) = folder_created(&dir.0) {
            assert!(created <= unix_now() + 5, "{created}");
        }
        assert_eq!(folder_created(&dir.0.join("missing")), None);
    }

    #[test]
    fn the_install_is_kept_in_a_file_and_read_back() {
        let dir = TempDir::new();
        let path = dir.install_file();
        assert_eq!(Install::read(&path), None, "none yet");

        let made = Install::create(&path, ID.to_owned(), day("2026-11-30")).unwrap();
        assert_eq!(made, install("2026-11-30"));
        assert_eq!(Install::read(&path), Some(made));
        assert!(
            !path.with_extension("json.tmp").exists(),
            "the temporary file becomes the install"
        );
        // The file is plain JSON with these two fields: the guide describes it.
        assert_eq!(
            fs::read_to_string(&path)
                .unwrap()
                .split_whitespace()
                .collect::<String>(),
            format!(r#"{{"id":"{ID}","installed":"2026-11-30"}}"#)
        );
    }

    #[test]
    fn a_file_that_is_no_install_is_none() {
        let dir = TempDir::new();
        let path = dir.install_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for text in [
            "",
            "junk",
            r#"{"id": "not-an-id", "installed": "2026-11-30"}"#,
            r#"{"id": "0F8C3A2E-6B1D-4C5E-9A7F-2D4B6E8C0A1F", "installed": "2026-11-30"}"#,
            r#"{"id": "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f", "installed": "2026-02-30"}"#,
            r#"{"id": "0f8c3a2e-6b1d-4c5e-9a7f-2d4b6e8c0a1f"}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(Install::read(&path), None, "{text:?}");
        }
    }

    #[test]
    fn an_install_that_cannot_be_kept_is_an_error() {
        let dir = TempDir::new();
        // A file where the folder should be.
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join("data"), "in the way").unwrap();
        assert!(Install::create(&dir.install_file(), ID.to_owned(), day("2026-11-30")).is_err());
    }

    #[test]
    fn new_ids_are_random_version_4_uuids() {
        let (first, second) = (new_id(), new_id());
        assert!(is_install_id(&first), "{first}");
        assert!(is_install_id(&second), "{second}");
        assert_ne!(first, second);
    }

    #[test]
    fn the_first_run_with_statistics_makes_the_install_and_every_later_one_finds_it() {
        let dir = TempDir::new();
        let file = dir.install_file();
        let (now, later) = (noon("2026-12-04"), noon("2026-12-09"));

        let (made, new) = Install::read_or_create(&file, now, true, None).unwrap();
        assert!(new);
        assert!(is_install_id(&made.id));
        assert_eq!(
            made.installed,
            day("2026-12-04"),
            "the day of the first start"
        );

        // Turned off and on again, or the next start, days later: the same install.
        let (found, new) = Install::read_or_create(&file, later, false, Some(now)).unwrap();
        assert!(!new);
        assert_eq!(found, made);
    }

    #[test]
    fn an_install_that_ran_without_statistics_begins_when_its_folder_was_made() {
        let dir = TempDir::new();
        let now = noon("2026-12-09");
        let created = noon("2026-11-02");
        let (made, new) =
            Install::read_or_create(&dir.install_file(), now, false, Some(created)).unwrap();
        assert!(new, "it has no id yet");
        assert_eq!(made.installed, day("2026-11-02"));
    }

    #[test]
    fn an_install_file_nobody_can_read_makes_a_new_install() {
        let dir = TempDir::new();
        let file = dir.install_file();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "junk").unwrap();
        let (made, new) = Install::read_or_create(&file, noon("2026-12-04"), false, None).unwrap();
        assert!(new);
        assert_eq!(Install::read(&file), Some(made), "kept in its place");
    }

    #[test]
    fn turning_statistics_off_deletes_the_numbers_and_keeps_the_install() {
        let dir = TempDir::new();
        let (install_file, numbers_file) = (dir.install_file(), dir.usage_file());
        let (made, _) =
            Install::read_or_create(&install_file, noon("2026-12-04"), true, None).unwrap();
        let mut ledger = Ledger::new();
        ledger.add(day("2026-12-04"), UsageCount::PriceCheck, 3);
        ledger.save(&numbers_file).unwrap();
        // What a save that was cut short leaves beside it.
        fs::write(numbers_file.with_extension("json.tmp"), "{").unwrap();

        remove_numbers(&numbers_file);
        assert!(!numbers_file.exists());
        assert!(!numbers_file.with_extension("json.tmp").exists());
        assert_eq!(Ledger::load(&numbers_file), Ledger::new());
        // What isn't there is no trouble.
        remove_numbers(&numbers_file);

        // Turned on again: the same id, and no numbers from before.
        let (again, new) =
            Install::read_or_create(&install_file, noon("2026-12-05"), false, None).unwrap();
        assert!(!new);
        assert_eq!(again, made);
    }

    // --- The numbers ---

    #[test]
    fn counts_add_up_within_a_day_and_start_over_with_the_next() {
        let mut ledger = Ledger::new();
        let (first, second) = (day("2026-12-04"), day("2026-12-05"));
        ledger.add(first, UsageCount::PriceCheck, 1);
        ledger.add(first, UsageCount::PriceCheck, 1);
        ledger.add(first, UsageCount::LinkWiki, 1);
        ledger.add(second, UsageCount::PriceCheck, 1);

        assert_eq!(count_of(&ledger, "2026-12-04", UsageCount::PriceCheck), 2);
        assert_eq!(count_of(&ledger, "2026-12-04", UsageCount::LinkWiki), 1);
        assert_eq!(count_of(&ledger, "2026-12-05", UsageCount::PriceCheck), 1);
        assert_eq!(count_of(&ledger, "2026-12-05", UsageCount::LinkWiki), 0);
        ledger.add(second, UsageCount::TourFinished, 0);
        assert_eq!(
            ledger.days[&second].counts.len(),
            1,
            "a count of none is not there"
        );
    }

    #[test]
    fn a_day_turns_at_moscows_midnight() {
        // Counting through 20:59:59 UTC and 21:00:00 UTC: the Moscow day turns between them.
        let turn = day("2026-12-05").start();
        let mut ledger = Ledger::new();
        ledger.add(Day::of(turn - 1), UsageCount::Start, 1);
        ledger.add(Day::of(turn), UsageCount::Start, 1);
        assert_eq!(count_of(&ledger, "2026-12-04", UsageCount::Start), 1);
        assert_eq!(count_of(&ledger, "2026-12-05", UsageCount::Start), 1);
    }

    #[test]
    fn a_game_minute_counts_for_the_day_and_for_the_xp_overlay_when_it_was_shown() {
        let today = day("2026-12-04");
        let mut ledger = Ledger::new();
        ledger.game_minute(today, false);
        ledger.game_minute(today, true);
        ledger.game_minute(today, true);
        let usage = &ledger.days[&today];
        assert_eq!(usage.game_minutes, 3);
        assert_eq!(
            count_of(&ledger, "2026-12-04", UsageCount::XpOverlayMinutes),
            2
        );
    }

    #[test]
    fn numbers_stop_where_the_service_stops_reading() {
        let today = day("2026-12-04");
        let mut ledger = Ledger::new();
        ledger.add(today, UsageCount::PriceCheck, MAX_COUNT - 1);
        ledger.add(today, UsageCount::PriceCheck, 5);
        ledger.add(today, UsageCount::PriceCheck, u32::MAX);
        assert_eq!(
            count_of(&ledger, "2026-12-04", UsageCount::PriceCheck),
            MAX_COUNT
        );

        for _ in 0..MAX_GAME_MINUTES + 10 {
            ledger.game_minute(today, true);
        }
        assert_eq!(ledger.days[&today].game_minutes, MAX_GAME_MINUTES);
        assert_eq!(
            count_of(&ledger, "2026-12-04", UsageCount::XpOverlayMinutes),
            MAX_GAME_MINUTES
        );
        // So a report of them still passes the service's own check.
        let reports = ledger.pending(&install("2026-11-30"), "0.2.8", "ru");
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].check(), Ok(()));
    }

    #[test]
    fn a_week_is_kept_and_no_more() {
        let mut ledger = Ledger::new();
        let first = day("2026-12-01");
        for offset in 0..12 {
            ledger.add(first.minus(-offset), UsageCount::Start, 1);
        }
        let today = first.minus(-11);
        // 2026-12-05 .. 2026-12-12 are the eight days: today and the seven before it.
        let kept: Vec<String> = ledger.days.keys().map(ToString::to_string).collect();
        assert_eq!(kept.len(), (USAGE_LATE_DAYS + 1) as usize);
        assert_eq!(kept.first().map(String::as_str), Some("2026-12-05"));
        assert_eq!(kept.last().map(String::as_str), Some("2026-12-12"));
        assert_eq!(today.to_string(), "2026-12-12");
    }

    #[test]
    fn days_after_today_are_dropped_when_a_clock_is_set_back() {
        let mut ledger = Ledger::new();
        ledger.add(day("2026-12-09"), UsageCount::Start, 1);
        ledger.add(day("2026-12-04"), UsageCount::Start, 1);
        assert_eq!(
            ledger
                .days
                .keys()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["2026-12-04"],
            "the day the clock claimed is no day the service takes"
        );
    }

    // --- Reports and delivery ---

    #[test]
    fn a_report_tells_the_days_totals_for_the_install() {
        let today = day("2026-12-04");
        let mut ledger = Ledger::new();
        ledger.add(today, UsageCount::Start, 1);
        ledger.add(today, UsageCount::PriceCheck, 41);
        ledger.game_minute(today, false);

        let reports = ledger.pending(&install("2026-11-20"), "0.2.8", "ru");
        assert_eq!(reports.len(), 1);
        let report = &reports[0];
        assert_eq!(report.install, ID);
        assert_eq!(report.installed, day("2026-11-20"));
        assert_eq!(report.day, today);
        assert_eq!(
            (report.version.as_str(), report.lang.as_str()),
            ("0.2.8", "ru")
        );
        assert_eq!(report.game_minutes, 1);
        assert_eq!(
            report.counts,
            BTreeMap::from([("price_check".to_owned(), 41), ("start".to_owned(), 1)])
        );
        assert_eq!(report.check(), Ok(()), "what the service reads");
    }

    #[test]
    fn a_day_with_nothing_counted_says_nothing() {
        let mut ledger = Ledger::new();
        assert!(
            ledger
                .pending(&install("2026-11-20"), "0.2.8", "en")
                .is_empty()
        );
        ledger.days.insert(day("2026-12-04"), DayUsage::default());
        assert!(
            ledger
                .pending(&install("2026-11-20"), "0.2.8", "en")
                .is_empty()
        );
    }

    #[test]
    fn an_install_that_began_after_a_day_is_told_as_beginning_that_day() {
        // A clock set back leaves today before the day the install says it began.
        let today = day("2026-12-04");
        let mut ledger = Ledger::new();
        ledger.add(today, UsageCount::Start, 1);
        let reports = ledger.pending(&install("2026-12-06"), "0.2.8", "en");
        assert_eq!(reports[0].installed, today);
        assert_eq!(reports[0].check(), Ok(()));
        let mut broken = reports[0].clone();
        broken.installed = day("2026-12-06");
        assert_eq!(broken.check(), Err(UsageProblem::InstalledAfterDay));
    }

    #[test]
    fn a_day_is_sent_again_when_its_numbers_changed_since_the_service_took_them() {
        let today = day("2026-12-04");
        let who = install("2026-11-20");
        let mut ledger = Ledger::new();
        ledger.add(today, UsageCount::PriceCheck, 3);

        let first = ledger.pending(&who, "0.2.8", "ru").remove(0);
        assert_eq!(first.counts["price_check"], 3);
        ledger.settle(&first);
        assert!(
            ledger.pending(&who, "0.2.8", "ru").is_empty(),
            "nothing changed since the service took it"
        );

        // More of the same, and a new count, and a game minute: each is a change.
        ledger.add(today, UsageCount::PriceCheck, 2);
        let again = ledger.pending(&who, "0.2.8", "ru");
        assert_eq!(again.len(), 1);
        assert_eq!(
            again[0].counts["price_check"], 5,
            "the day's total, not the news"
        );
        ledger.settle(&again[0]);
        assert!(ledger.pending(&who, "0.2.8", "ru").is_empty());

        ledger.add(today, UsageCount::LinkWiki, 1);
        assert_eq!(ledger.pending(&who, "0.2.8", "ru").len(), 1);
        let on_its_way = ledger.pending(&who, "0.2.8", "ru").remove(0);
        ledger.settle(&on_its_way);
        ledger.game_minute(today, false);
        assert_eq!(ledger.pending(&who, "0.2.8", "ru").len(), 1);
    }

    #[test]
    fn what_changed_while_a_report_was_on_its_way_is_still_to_send() {
        let today = day("2026-12-04");
        let who = install("2026-11-20");
        let mut ledger = Ledger::new();
        ledger.add(today, UsageCount::PriceCheck, 1);
        let on_its_way = ledger.pending(&who, "0.2.8", "en").remove(0);

        // A check was made before the service answered.
        ledger.add(today, UsageCount::PriceCheck, 1);
        ledger.settle(&on_its_way);

        let left = ledger.pending(&who, "0.2.8", "en");
        assert_eq!(left.len(), 1, "the service has 1, the app has 2");
        assert_eq!(left[0].counts["price_check"], 2);
    }

    #[test]
    fn a_refused_report_is_dropped_until_its_day_changes() {
        let today = day("2026-12-04");
        let mut recorder = Recorder {
            install: Some(install("2026-11-20")),
            ledger: Ledger::new(),
            dirty: false,
        };
        recorder.count(UsageCount::Start, today);
        let report = recorder.pending("0.2.8", "en").remove(0);

        // A later is for trying again: the same numbers stay to be sent.
        recorder.answered(&report, Answer::Later { retry_after: None });
        assert_eq!(
            recorder.pending("0.2.8", "en"),
            std::slice::from_ref(&report)
        );

        // A no for good drops them, as a delivery would, and the same numbers are not sent again...
        recorder.answered(&report, Answer::Refused);
        assert!(recorder.pending("0.2.8", "en").is_empty());

        // ...but the day that counts more is sent, once, as the new totals.
        recorder.count(UsageCount::PriceCheck, today);
        let again = recorder.pending("0.2.8", "en");
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].counts["price_check"], 1);
        assert_eq!(again[0].counts["start"], 1);
        recorder.answered(&again[0], Answer::Taken);
        assert!(recorder.pending("0.2.8", "en").is_empty());
    }

    #[test]
    fn a_day_the_week_has_left_behind_is_dropped_with_its_unsent_numbers() {
        let who = install("2026-11-01");
        let mut ledger = Ledger::new();
        ledger.add(day("2026-12-01"), UsageCount::Start, 1);
        // The app is off for ten days; the day it comes back, the old day is too old to send.
        ledger.add(day("2026-12-11"), UsageCount::Start, 1);
        let reports = ledger.pending(&who, "0.2.8", "ru");
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].day, day("2026-12-11"));
    }

    #[test]
    fn the_oldest_day_goes_first() {
        let who = install("2026-11-01");
        let mut ledger = Ledger::new();
        for text in ["2026-12-05", "2026-12-03", "2026-12-04"] {
            ledger.days.insert(
                day(text),
                DayUsage {
                    game_minutes: 1,
                    ..DayUsage::default()
                },
            );
        }
        let days: Vec<_> = ledger
            .pending(&who, "0.2.8", "ru")
            .iter()
            .map(|report| report.day.to_string())
            .collect();
        assert_eq!(days, ["2026-12-03", "2026-12-04", "2026-12-05"]);
    }

    #[test]
    fn the_numbers_are_kept_in_a_file_and_read_back() {
        let dir = TempDir::new();
        let path = dir.usage_file();
        assert_eq!(Ledger::load(&path), Ledger::new(), "none yet");

        let who = install("2026-11-20");
        let mut ledger = Ledger::new();
        ledger.add(day("2026-12-03"), UsageCount::Start, 1);
        ledger.add(day("2026-12-04"), UsageCount::PriceCheck, 41);
        ledger.game_minute(day("2026-12-04"), true);
        let report = ledger.pending(&who, "0.2.8", "ru").remove(1);
        assert_eq!(report.day, day("2026-12-04"));
        ledger.settle(&report);
        ledger.add(day("2026-12-04"), UsageCount::LinkTrade, 1);

        ledger.save(&path).unwrap();
        assert_eq!(Ledger::load(&path), ledger);
        assert!(
            !path.with_extension("json.tmp").exists(),
            "the temporary file becomes the numbers"
        );
        // Days are keyed as the protocol writes them; `sent` is there only for a day that was.
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""2026-12-04""#), "{text}");
        assert_eq!(text.matches("\"sent\"").count(), 1, "{text}");
    }

    #[test]
    fn numbers_nobody_can_read_are_counted_anew() {
        let dir = TempDir::new();
        let path = dir.usage_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for text in [
            "",
            "junk",
            r#"{"days": {"2026-02-30": {}}}"#,
            r#"{"days": 7}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(Ledger::load(&path), Ledger::new(), "{text:?}");
        }
        // Fields a newer app added, and ones this one lacks, are no trouble.
        fs::write(
            &path,
            r#"{"days": {"2026-12-04": {"counts": {"start": 2, "from_the_future": 9}, "added": 1}}, "also": []}"#,
        )
        .unwrap();
        let ledger = Ledger::load(&path);
        assert_eq!(count_of(&ledger, "2026-12-04", UsageCount::Start), 2);
        assert_eq!(ledger.days[&day("2026-12-04")].game_minutes, 0);
    }

    #[test]
    fn the_service_answers_in_three_ways() {
        for status in [200, 201, 204, 299] {
            assert_eq!(answer(status, None), Answer::Taken, "{status}");
        }
        for status in [400, 413] {
            assert_eq!(answer(status, None), Answer::Refused, "{status}");
        }
        let later = |retry_after| Answer::Later { retry_after };
        for status in [301, 302, 401, 403, 404, 408, 500, 502, 503, 504] {
            assert_eq!(answer(status, None), later(None), "{status}");
        }
        assert_eq!(
            answer(429, Some("120")),
            later(Some(Duration::from_secs(120)))
        );
        assert_eq!(
            answer(503, Some(" 7 ")),
            later(Some(Duration::from_secs(7)))
        );
        for said in ["", "soon", "-5", "1.5", "Wed, 21 Oct 2026 07:28:00 GMT"] {
            assert_eq!(answer(429, Some(said)), later(None), "{said:?}");
        }
        // Whatever it said, a yes and a no for good stand.
        assert_eq!(answer(204, Some("120")), Answer::Taken);
        assert_eq!(answer(400, Some("120")), Answer::Refused);
    }

    // --- Sending ---

    /// What a [`Canned`] client was asked.
    #[derive(Debug, Clone, PartialEq)]
    struct Seen {
        method: String,
        uri: String,
        content_type: Option<String>,
        follows_no_redirect: bool,
        limit: Option<Duration>,
        body: Vec<u8>,
    }

    /// A client that reaches nowhere: it answers every request as `reply` says -- a status, a
    /// `Retry-After` and a body, or a failure to connect -- and keeps what it was asked.
    struct Canned {
        reply: Result<(u16, Option<&'static str>, &'static str), &'static str>,
        seen: Mutex<Vec<Seen>>,
    }

    impl Canned {
        fn answering(
            status: u16,
            retry_after: Option<&'static str>,
            body: &'static str,
        ) -> Arc<Canned> {
            Arc::new(Canned {
                reply: Ok((status, retry_after, body)),
                seen: Mutex::new(Vec::new()),
            })
        }

        fn failing(error: &'static str) -> Arc<Canned> {
            Arc::new(Canned {
                reply: Err(error),
                seen: Mutex::new(Vec::new()),
            })
        }

        fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl HttpClient for Canned {
        fn user_agent(&self) -> Option<&http_client::http::HeaderValue> {
            None
        }

        fn proxy(&self) -> Option<&http_client::Url> {
            None
        }

        fn send(
            &self,
            request: http_client::Request<AsyncBody>,
        ) -> futures::future::BoxFuture<'static, anyhow::Result<http_client::Response<AsyncBody>>>
        {
            let (parts, body) = request.into_parts();
            let body = match body.0 {
                http_client::Inner::Bytes(bytes) => bytes.into_inner().to_vec(),
                _ => panic!("the report is sent as bytes"),
            };
            self.seen.lock().unwrap().push(Seen {
                method: parts.method.to_string(),
                uri: parts.uri.to_string(),
                content_type: parts
                    .headers
                    .get(CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned),
                follows_no_redirect: parts.extensions.get::<RedirectPolicy>()
                    == Some(&RedirectPolicy::NoFollow),
                limit: parts
                    .extensions
                    .get::<http_client::RequestTimeout>()
                    .map(|timeout| timeout.0),
                body,
            });
            let reply = self.reply;
            Box::pin(async move {
                let (status, retry_after, text) = reply.map_err(|error| anyhow::anyhow!(error))?;
                let mut response = http_client::Response::builder().status(status);
                if let Some(seconds) = retry_after {
                    response = response.header(RETRY_AFTER, seconds);
                }
                Ok(response.body(AsyncBody::from(text))?)
            })
        }
    }

    fn client(canned: &Arc<Canned>) -> Arc<dyn HttpClient> {
        canned.clone()
    }

    /// A day's report as the ledger builds it.
    fn report() -> UsageReport {
        let mut ledger = Ledger::new();
        ledger.add(day("2026-12-04"), UsageCount::PriceCheck, 41);
        ledger.game_minute(day("2026-12-04"), false);
        ledger
            .pending(&install("2026-11-20"), "0.2.8", "ru")
            .remove(0)
    }

    #[test]
    fn a_report_goes_to_the_usage_path_as_json_and_nothing_else() {
        let canned = Canned::answering(204, None, "");
        let report = report();
        let answer = futures::executor::block_on(deliver(&client(&canned), &report));
        assert_eq!(answer, Answer::Taken);

        let seen = canned.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, "POST");
        assert_eq!(seen[0].uri, oracle_protocol::url(USAGE_PATH));
        assert_eq!(seen[0].content_type.as_deref(), Some("application/json"));
        assert!(seen[0].follows_no_redirect, "a redirect isn't followed");
        assert_eq!(
            seen[0].limit,
            Some(REQUEST_LIMIT),
            "it has its own time limit"
        );
        assert_eq!(
            serde_json::from_slice::<UsageReport>(&seen[0].body).unwrap(),
            report
        );
        assert!(
            seen[0].body.len() < oracle_protocol::MAX_USAGE_BODY_BYTES,
            "within what the service reads"
        );
    }

    #[test]
    fn what_the_service_says_decides_what_becomes_of_a_report() {
        let report = report();
        for (status, retry_after, expected) in [
            (204, None, Answer::Taken),
            (400, None, Answer::Refused),
            (
                429,
                Some("120"),
                Answer::Later {
                    retry_after: Some(Duration::from_secs(120)),
                },
            ),
            (503, None, Answer::Later { retry_after: None }),
        ] {
            let canned = Canned::answering(status, retry_after, "a reason, in words");
            let answer = futures::executor::block_on(deliver(&client(&canned), &report));
            assert_eq!(answer, expected, "{status}");
            assert_eq!(canned.seen().len(), 1, "one request, however it went");
        }
    }

    #[test]
    fn a_service_that_cannot_be_reached_is_a_later() {
        let canned = Canned::failing("connection refused");
        let answer = futures::executor::block_on(deliver(&client(&canned), &report()));
        assert_eq!(answer, Answer::Later { retry_after: None });
        assert_eq!(canned.seen().len(), 1);
    }

    #[test]
    fn a_report_that_breaks_a_rule_is_not_even_sent() {
        let canned = Canned::answering(204, None, "");
        let mut report = report();
        report.lang = "de".to_owned();
        let answer = futures::executor::block_on(deliver(&client(&canned), &report));
        assert_eq!(answer, Answer::Refused, "it would only earn a 400");
        assert!(canned.seen().is_empty());
    }

    /// The whole way of a day's numbers, with the service answering as told: counted, sent,
    /// sent again when it changed, dropped when refused, sent as often as the service takes it.
    #[test]
    fn a_day_is_delivered_again_after_a_change_and_dropped_when_the_service_refuses_it() {
        let today = day("2026-12-04");
        let mut recorder = Recorder {
            install: Some(install("2026-11-20")),
            ledger: Ledger::new(),
            dirty: false,
        };
        // Delivers whatever is pending, as the sender does, and says what it took.
        let deliver_all = |recorder: &mut Recorder, canned: &Arc<Canned>| {
            for report in recorder.pending("0.2.8", "en") {
                let answer = futures::executor::block_on(deliver(&client(canned), &report));
                recorder.answered(&report, answer);
            }
        };
        let told = |canned: &Arc<Canned>| -> Vec<u32> {
            canned
                .seen()
                .iter()
                .map(|seen| {
                    let report: UsageReport = serde_json::from_slice(&seen.body).unwrap();
                    report.counts["price_check"]
                })
                .collect()
        };

        // A day that is taken is not sent again until it changes.
        let canned = Canned::answering(204, None, "");
        recorder.count(UsageCount::PriceCheck, today);
        deliver_all(&mut recorder, &canned);
        deliver_all(&mut recorder, &canned);
        assert_eq!(told(&canned), [1], "nothing changed the second time");
        recorder.count(UsageCount::PriceCheck, today);
        deliver_all(&mut recorder, &canned);
        assert_eq!(told(&canned), [1, 2], "the day's total, once it changed");

        // A service that can't take it now is asked again, with the same numbers.
        let busy = Canned::answering(503, None, "");
        recorder.count(UsageCount::PriceCheck, today);
        deliver_all(&mut recorder, &busy);
        deliver_all(&mut recorder, &busy);
        assert_eq!(told(&busy), [3, 3]);

        // A refusal drops the numbers: not asked again as they are...
        let refusing = Canned::answering(400, None, "the day is too old");
        deliver_all(&mut recorder, &refusing);
        deliver_all(&mut recorder, &refusing);
        assert_eq!(told(&refusing), [3], "asked once");
        // ...but asked for the day's new totals once it counts more.
        recorder.count(UsageCount::PriceCheck, today);
        deliver_all(&mut recorder, &refusing);
        assert_eq!(told(&refusing), [3, 4]);
    }

    // --- The schedule ---

    /// An instant to count from; the tests only add to it.
    fn start() -> Instant {
        Instant::now()
    }

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn the_first_attempt_comes_shortly_after_the_start() {
        let now = start();
        let pacer = Pacer::new(now, FIRST_DELAY);
        assert_eq!(pacer.wait(now), secs(30));
        assert_eq!(pacer.wait(now + secs(29)), secs(1));
        assert_eq!(pacer.wait(now + secs(30)), Duration::ZERO);
        assert_eq!(
            pacer.wait(now + secs(500)),
            Duration::ZERO,
            "overdue is due"
        );
    }

    #[test]
    fn a_report_that_got_through_waits_a_quarter_of_an_hour() {
        let now = start();
        let mut pacer = Pacer::new(now, FIRST_DELAY);
        pacer.sent(now + secs(31));
        assert_eq!(pacer.wait(now + secs(31)), secs(15 * 60));
        // Nothing to say is waited out the same.
        pacer.nothing_to_send(now + secs(1000));
        assert_eq!(pacer.wait(now + secs(1000)), secs(15 * 60));
    }

    #[test]
    fn failures_back_off_by_doubling_up_to_a_quarter_of_an_hour() {
        let now = start();
        let mut pacer = Pacer::new(now, FIRST_DELAY);
        let mut at = now;
        let mut waits = Vec::new();
        for _ in 0..7 {
            pacer.failed(at, None);
            let wait = pacer.wait(at);
            waits.push(wait.as_secs());
            at += wait;
        }
        assert_eq!(waits, [60, 120, 240, 480, 900, 900, 900]);

        // A report that gets through starts the count over.
        pacer.sent(at);
        pacer.failed(at, None);
        assert_eq!(pacer.wait(at), secs(60));
    }

    #[test]
    fn a_retry_after_longer_than_the_backoff_wins_up_to_an_hour() {
        let now = start();
        let mut pacer = Pacer::new(now, FIRST_DELAY);
        pacer.failed(now, Some(secs(600)));
        assert_eq!(
            pacer.wait(now),
            secs(600),
            "the service asked for ten minutes"
        );
        pacer.failed(now, Some(secs(5)));
        assert_eq!(
            pacer.wait(now),
            secs(120),
            "a short one is no shorter than the backoff"
        );
        pacer.failed(now, Some(secs(24 * 3600)));
        assert_eq!(
            pacer.wait(now),
            secs(3600),
            "a day is more than anyone should be asked for"
        );
    }

    #[test]
    fn the_days_turn_brings_the_attempt_forward_but_not_through_a_wait() {
        let now = start();
        let mut pacer = Pacer::new(now, FIRST_DELAY);
        pacer.sent(now);
        assert_eq!(pacer.wait(now), secs(900));
        pacer.bring_forward(now + secs(100), secs(40));
        assert_eq!(
            pacer.wait(now + secs(100)),
            secs(40),
            "sooner than the quarter hour"
        );
        // Later than what is planned asks nothing.
        pacer.bring_forward(now + secs(100), secs(500));
        assert_eq!(pacer.wait(now + secs(100)), secs(40));

        // The service said to wait: the turn doesn't ask it sooner.
        pacer.failed(now + secs(200), Some(secs(600)));
        pacer.bring_forward(now + secs(300), Duration::ZERO);
        assert_eq!(pacer.wait(now + secs(300)), secs(500));
    }

    #[test]
    fn turning_statistics_on_again_asks_for_an_attempt_soon() {
        let now = start();
        let mut pacer = Pacer::new(now, FIRST_DELAY);
        pacer.sent(now);
        pacer.restart(now + secs(60), FIRST_DELAY);
        assert_eq!(pacer.wait(now + secs(60)), secs(30));
        pacer.failed(now + secs(60), Some(secs(600)));
        pacer.restart(now + secs(70), FIRST_DELAY);
        assert_eq!(pacer.wait(now + secs(70)), secs(590), "a wait still holds");
    }

    #[test]
    fn the_day_turns_at_moscows_midnight_by_the_clock() {
        let turn = day("2026-12-05").start();
        assert_eq!(until_day_turn(turn), secs(86_400));
        assert_eq!(until_day_turn(turn - 1), secs(1));
        assert_eq!(until_day_turn(turn + 3600), secs(86_400 - 3600));
    }

    #[test]
    fn installs_ask_at_the_turn_a_few_seconds_apart() {
        let spread = day_turn_spread(ID);
        assert!(spread < secs(60), "{spread:?}");
        assert_eq!(spread, day_turn_spread(ID), "the same for an install");
        let spreads: std::collections::BTreeSet<_> =
            (0..64).map(|_| day_turn_spread(&new_id())).collect();
        assert!(spreads.len() > 10, "{} different spreads", spreads.len());
        assert_eq!(day_turn_spread(""), Duration::ZERO);
        assert_eq!(day_turn_spread("not hex at all"), Duration::ZERO);
    }

    // --- The recorder ---

    #[test]
    fn nothing_is_counted_without_an_install() {
        let today = day("2026-12-04");
        let mut recorder = Recorder::new();
        recorder.count(UsageCount::PriceCheck, today);
        recorder.tick(true, true, today);
        assert!(recorder.ledger.days.is_empty());
        assert!(!recorder.dirty);
        assert!(recorder.pending("0.2.8", "en").is_empty());
    }

    #[test]
    fn a_minute_counts_only_while_the_game_runs() {
        let today = day("2026-12-04");
        let mut recorder = Recorder {
            install: Some(install("2026-12-01")),
            ledger: Ledger::new(),
            dirty: false,
        };
        recorder.tick(false, false, today);
        assert!(recorder.ledger.days.is_empty(), "no game, no minute");
        assert!(!recorder.dirty);

        recorder.tick(true, false, today);
        recorder.tick(true, true, today);
        assert!(recorder.dirty);
        assert_eq!(recorder.ledger.days[&today].game_minutes, 2);
        assert_eq!(
            count_of(&recorder.ledger, "2026-12-04", UsageCount::XpOverlayMinutes),
            1
        );
        // The overlay can only be shown while the game runs.
        recorder.tick(false, true, today);
        assert_eq!(recorder.ledger.days[&today].game_minutes, 2);
    }

    #[test]
    fn counting_marks_the_numbers_for_the_next_write() {
        let today = day("2026-12-04");
        let mut recorder = Recorder {
            install: Some(install("2026-12-01")),
            ledger: Ledger::new(),
            dirty: false,
        };
        recorder.count(UsageCount::Start, today);
        recorder.count(UsageCount::StartAutostart, today);
        assert!(recorder.dirty);
        assert_eq!(
            count_of(&recorder.ledger, "2026-12-04", UsageCount::Start),
            1
        );
        assert_eq!(
            count_of(&recorder.ledger, "2026-12-04", UsageCount::StartAutostart),
            1
        );
    }

    // --- The uninstaller ---

    #[test]
    fn the_uninstaller_names_an_install_only_while_statistics_are_on() {
        let who = install("2026-11-20");
        let report = uninstall_report(true, Some(&who), false, "0.2.8").unwrap();
        assert_eq!(report.install, ID);
        assert_eq!(report.installed, day("2026-11-20"));
        assert_eq!(report.version, "0.2.8");
        assert_eq!(report.check(), Ok(()));

        // Statistics off, a developer's build, or no id: nothing is told.
        assert_eq!(uninstall_report(false, Some(&who), false, "0.2.8"), None);
        assert_eq!(uninstall_report(true, Some(&who), true, "0.2.8"), None);
        assert_eq!(uninstall_report(true, None, false, "0.2.8"), None);
    }
}
