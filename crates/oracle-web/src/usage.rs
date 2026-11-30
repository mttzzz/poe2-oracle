//! Which counters a request moves. The handlers say what happened -- the app opened a stream or
//! checked for updates, a page was served, a file went out -- and this decides what it counts
//! as, in the background and in one write to the store: no answer waits on a count.
//!
//! The app is a request whose User-Agent is its own ([`AppAgent`]); everything else is a visitor.
//! Every name made of a version goes through [`Version::bound`] with the versions of the newest
//! published releases, so a request can't make counters up. A developer's build says so on its
//! first connection ([`Start::dev`]), and that start is counted as nothing but a developer's
//! start; a player who turned statistics off says so ([`Start::nostats`]), and the start counts as
//! that and as none of its flags.
//!
//! Two kinds of sender count as little as possible. A request from the owner's address
//! ([`crate::owners`]) counts nothing but one `owner_request` in place of everything it would
//! have counted. A bot ([`crate::bots`]) that loads a page or takes a release file counts as a
//! bot's page or download and nothing else.
//!
//! A person's page and installer download also move the visitor's row of the day
//! ([`crate::rows::SiteDay`]), whose key is the id in their visitor cookie ([`crate::visitors`]).

use std::sync::Arc;

use oracle_protocol::Day;

use crate::agent::{AppAgent, Start, Version};
use crate::distinct::{Uniq, Who};
use crate::rows::{self, Kind, Visit};
use crate::stats::{Source, Stat, Versioned};
use crate::store::{Slot, Write};
use crate::{App, limits, moscow};

/// The app, or any client, opened an event stream, or was turned away for want of a place (`opened`
/// false), with the `start` its request reported -- none on a reconnection. `agent` is the app's
/// when the request is from the app.
///
/// A stream that opened counts as one ([`Stat::EventStream`]) whoever opened it. The install of the
/// app counts as active whether or not it got a place; its stream counts only when it did, as
/// [`Stat::AppConn`] does. The start's flags count either way: a start is the app's fact, not the
/// stream's.
pub fn stream(
    app: &Arc<App>,
    who: Who,
    agent: Option<AppAgent>,
    start: Option<Start>,
    opened: bool,
) {
    if !opened && agent.is_none() {
        return;
    }
    let app = app.clone();
    tokio::spawn(async move {
        stream_task(
            &app,
            &who,
            agent.as_ref(),
            start.as_ref(),
            opened,
            moscow::now(),
        )
        .await;
    });
}

async fn stream_task(
    app: &App,
    who: &Who,
    agent: Option<&AppAgent>,
    start: Option<&Start>,
    opened: bool,
    now: i64,
) {
    if app.owner_request(who, now).await {
        return;
    }
    let mut writes = Vec::new();
    if opened {
        writes.push(Stat::EventStream.write(now));
    }
    if let Some(agent) = agent {
        writes.extend(stream_writes(app, who, agent, start, opened, now).await);
    }
    if !writes.is_empty() {
        app.store.record(&writes, now).await;
    }
}

async fn stream_writes(
    app: &App,
    who: &Who,
    agent: &AppAgent,
    start: Option<&Start>,
    opened: bool,
    now: i64,
) -> Vec<Write> {
    if start.is_some_and(|start| start.dev) {
        return vec![Stat::AppStartDev.write(now)];
    }
    let known = app.releases.known_versions().await;
    let version = Version::bound(agent.version(), &known);
    let mut writes = active_writes(app, who, &version, now).await;
    if opened {
        writes.push(Stat::AppConn.write(now));
        writes.push(Versioned::AppConn(version.clone()).write(now));
    }
    match start {
        // Statistics off: that a run began, and nothing of what the start would say.
        Some(start) if start.nostats => writes.push(Stat::AppStartNostats.write(now)),
        Some(start) => {
            writes.push(Stat::AppStart.write(now));
            writes.push(Stat::AppStartLang(start.lang).write(now));
            if start.first {
                writes.push(Stat::InstallNew.write(now));
            }
            if let (Some(from), Some(to)) = (start.from.as_deref(), agent.version())
                && update_taken(from, to)
            {
                let from = Version::bound(Some(from), &known);
                writes.push(Versioned::UpdateApplied { from, to: version }.write(now));
            }
        }
        None => {}
    }
    writes
}

/// Whether a start on `to` right after one on `from` is an update: both are versions and `to` is
/// the newer. Going back to an older one isn't.
fn update_taken(from: &str, to: &str) -> bool {
    match (semver::Version::parse(from), semver::Version::parse(to)) {
        (Ok(from), Ok(to)) => from.cmp_precedence(&to).is_lt(),
        _ => false,
    }
}

/// The app checked for updates: counted as an update check, and its install as active in the day
/// and the week.
pub fn update_checked(app: &Arc<App>, who: Who, agent: AppAgent) {
    let app = app.clone();
    tokio::spawn(async move {
        check_task(&app, &who, &agent, moscow::now()).await;
    });
}

async fn check_task(app: &App, who: &Who, agent: &AppAgent, now: i64) {
    if app.owner_request(who, now).await {
        return;
    }
    let mut writes = vec![Stat::UpdateCheck.write(now)];
    writes.extend(active(app, who, agent, now).await);
    app.store.record(&writes, now).await;
}

/// The app is still holding a stream as a new day begins ([`crate::events`]): its install counts
/// as active in the day and the week. `now` is the clock's, or a test's.
pub fn app_active_at(app: &Arc<App>, who: Who, agent: AppAgent, now: i64) {
    let app = app.clone();
    tokio::spawn(async move {
        // Its stream counted the owner's request when it opened; this is no request.
        if app.is_owner(&who, now).await {
            return;
        }
        let writes = active(&app, &who, &agent, now).await;
        app.store.record(&writes, now).await;
    });
}

async fn active(app: &App, who: &Who, agent: &AppAgent, now: i64) -> Vec<Write> {
    let known = app.releases.known_versions().await;
    let version = Version::bound(agent.version(), &known);
    active_writes(app, who, &version, now).await
}

/// An active install's share of the distinct counts: the day's, the week's and its version's.
/// None of them when the store can't give the salts.
async fn active_writes(app: &App, who: &Who, version: &Version, now: i64) -> Vec<Write> {
    let mut writes = Vec::new();
    if let Some(salt) = app
        .salts
        .of(&app.store, Uniq::AppDay.period(now), now)
        .await
    {
        let install = who.install(&salt);
        writes.push(Uniq::AppDay.write(install, now));
        writes.push(Uniq::AppDayVersion(version.clone()).write(install, now));
    }
    if let Some(salt) = app
        .salts
        .of(&app.store, Uniq::AppWeek.period(now), now)
        .await
    {
        writes.push(Uniq::AppWeek.write(who.install(&salt), now));
    }
    writes
}

/// A page of the site was served to a GET, from a link tagged with `tag` or not. `visit` is the
/// visitor's id -- the one in their cookie, or the one the page gave them -- with what the page
/// adds to their day; none for a visitor that has no id, or no row (a bot).
pub fn page_loaded(app: &Arc<App>, who: Who, tag: Option<Source>, visit: Option<(String, Visit)>) {
    let app = app.clone();
    tokio::spawn(async move {
        page_task(&app, &who, tag, visit.as_ref(), moscow::now()).await;
    });
}

async fn page_task(
    app: &App,
    who: &Who,
    tag: Option<Source>,
    visit: Option<&(String, Visit)>,
    now: i64,
) {
    if app.owner_request(who, now).await {
        return;
    }
    if who.bot() {
        app.store.record(&[Stat::BotPageView.write(now)], now).await;
        return;
    }
    let writes = page_writes(app, who, tag, now).await;
    app.store.record(&writes, now).await;
    if let Some((visitor, visit)) = visit {
        keep_visit(app, who, visitor, visit, now).await;
    }
}

async fn page_writes(app: &App, who: &Who, tag: Option<Source>, now: i64) -> Vec<Write> {
    let mut writes = vec![Stat::PageView.write(now)];
    writes.extend(tag.map(|tag| Stat::Visit(tag).write(now)));
    if let Some(salt) = app
        .salts
        .of(&app.store, Uniq::SiteDay.period(now), now)
        .await
    {
        let visitor = who.visitor(&salt);
        writes.push(Uniq::SiteDay.write(visitor, now));
        writes.extend(tag.map(|tag| Uniq::SiteDayFrom(tag).write(visitor, now)));
    }
    writes
}

/// Adds `visit` to the day of the visitor with the id `visitor`, in the hash of the day the clock
/// is on: a visitor new to the day takes one of the rows `who` may make, and a place in the hash.
async fn keep_visit(app: &App, who: &Who, visitor: &str, visit: &Visit, now: i64) {
    let day = Day::of(now);
    let key = Kind::Site.key(day);
    let slot = Slot {
        key: &key,
        field: visitor,
        expires_at: rows::expires_at(day),
        max_rows: rows::MAX_ROWS,
    };
    let budget = limits::new_visitors(who.client(), now);
    app.store.merge_visit(&slot, visit, &budget, now).await;
}

/// A release file went out to `who`: what the download says of itself and of its visitor.
#[derive(Clone, Debug)]
pub struct Download {
    /// What the file counts as: the app's installer ([`Stat::Download`]), the data pack, or any
    /// other file of a release.
    pub stat: Stat,
    /// The release's version, which an installer downloaded by the updater counts under.
    pub version: String,
    /// Whether the updater took the file: its User-Agent is the app's.
    pub by_updater: bool,
    /// The landing tag the request carried, which counts the installer's download for the site by
    /// where it came from.
    pub tag: Option<Source>,
    /// The visitor cookie's id and where the visitor came from, when the browser carried one.
    pub visitor: Option<(String, &'static str)>,
}

/// A release file went out to a request from `who`: to the updater when its User-Agent is the
/// app's, else to whoever pressed a link, the site's button or another -- which counts, by the
/// landing tag the request carries, where they came from. A bot's download counts as that.
pub fn file_downloaded(app: &Arc<App>, who: Who, download: Download) {
    let app = app.clone();
    tokio::spawn(async move {
        download_task(&app, &who, &download, moscow::now()).await;
    });
}

async fn download_task(app: &App, who: &Who, download: &Download, now: i64) {
    if app.owner_request(who, now).await {
        return;
    }
    if who.bot() {
        app.store.record(&[Stat::BotDownload.write(now)], now).await;
        return;
    }
    let installer = download.stat == Stat::Download;
    let mut writes = vec![download.stat.write(now)];
    if installer {
        writes.extend(
            installer_writes(
                app,
                download.by_updater,
                &download.version,
                download.tag,
                now,
            )
            .await,
        );
    }
    app.store.record(&writes, now).await;
    // The installer taken by a person's browser marks the visitor's day.
    if installer
        && !download.by_updater
        && let Some((visitor, source)) = &download.visitor
    {
        let visit = Visit {
            pages: 0,
            source,
            lang: None,
            downloaded: true,
            new: false,
        };
        keep_visit(app, who, visitor, &visit, now).await;
    }
}

async fn installer_writes(
    app: &App,
    by_updater: bool,
    version: &str,
    tag: Option<Source>,
    now: i64,
) -> Vec<Write> {
    if by_updater {
        let known = app.releases.known_versions().await;
        let version = Version::bound(Some(version), &known);
        return vec![
            Stat::DownloadUpdate.write(now),
            Versioned::DownloadUpdate(version).write(now),
        ];
    }
    let mut writes = vec![Stat::DownloadSite.write(now)];
    writes.extend(tag.map(|tag| Stat::DownloadSiteFrom(tag).write(now)));
    writes
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderMap;

    use crate::moscow::Week;
    use crate::stats::{Snapshot, snapshots};
    use crate::{Config, owners};

    use super::*;

    /// 2026-09-26 12:00 in Moscow.
    const NOON: i64 = 1_790_413_200;

    /// The service that has listed releases `tags`, a dry run otherwise.
    fn app_knowing(tags: &[&str]) -> Arc<App> {
        let app = App::new(Config::default()).unwrap();
        app.releases.listed(&crate::releases::published(tags));
        app
    }

    fn who(client: &str) -> Who {
        Who::test(client, "PoE2-Oracle/0.1.3")
    }

    /// A person's browser, behind `client`.
    fn person(client: &str) -> Who {
        Who::test(
            client,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0",
        )
    }

    fn app_at(version: &str) -> AppAgent {
        let mut headers = HeaderMap::new();
        let agent = format!("PoE2-Oracle/{version}");
        headers.insert("user-agent", agent.parse().unwrap());
        AppAgent::of(&headers).unwrap()
    }

    fn start(query: &str) -> Start {
        Start::of(Some(query)).unwrap()
    }

    /// What `writes` did, as a day's counts read back.
    async fn counted(app: &App, writes: &[Write], now: i64) -> Snapshot {
        app.store.record(writes, now).await;
        today(app, now).await
    }

    /// The day's counts as they stand.
    async fn today(app: &App, now: i64) -> Snapshot {
        snapshots(&app.store, &[Day::of(now)], now)
            .await
            .unwrap()
            .remove(0)
    }

    /// Makes `client` the owner's address in `app`.
    async fn owned_by(app: &App, client: &str) {
        assert!(owners::set(&app.store, &[client.to_owned()], NOON).await);
    }

    #[tokio::test]
    async fn an_install_is_active_once_a_day_and_an_update_does_not_make_it_two() {
        let app = app_knowing(&["v0.1.3", "v0.1.2"]);
        let (old, new) = (app_at("0.1.2"), app_at("0.1.3"));
        let mut writes = Vec::new();
        // The same install asks four times, on the old version and then on the new one; another
        // one on the new version, behind another address; a third on a version never released.
        for (client, agent) in [
            ("203.0.113.1", &old),
            ("203.0.113.1", &old),
            ("203.0.113.1", &new),
            ("203.0.113.1", &new),
            ("203.0.113.2", &new),
            ("203.0.113.3", &app_at("9.9.9")),
        ] {
            writes.extend(active(&app, &who(client), agent, NOON).await);
        }
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("uniq_app_day"), 3, "three addresses");
        assert_eq!(today.get("uniq_app_day_v_0.1.2"), 1);
        assert_eq!(
            today.get("uniq_app_day_v_0.1.3"),
            2,
            "an update is in both versions"
        );
        assert_eq!(today.get("uniq_app_day_v_other"), 1);
        // Nothing was opened or started: asking is not connecting.
        assert_eq!(today.get("app_conn"), 0);
        assert_eq!(today.get("app_start"), 0);
    }

    #[tokio::test]
    async fn the_week_counts_an_install_once_however_many_days_it_was_active() {
        let app = app_knowing(&["v0.1.3"]);
        let mut writes = Vec::new();
        // Monday to Saturday of one ISO week, one install every day, another on Friday only.
        let monday = Week::of(Day::of(NOON)).monday().start() + 3600;
        for day in 0..6 {
            writes.extend(
                active(
                    &app,
                    &who("203.0.113.1"),
                    &app_at("0.1.3"),
                    monday + day * Day::SECS,
                )
                .await,
            );
        }
        writes.extend(
            active(
                &app,
                &who("203.0.113.2"),
                &app_at("0.1.3"),
                monday + 4 * Day::SECS,
            )
            .await,
        );
        app.store.record(&writes, NOON).await;
        let key = crate::distinct::week_key(Week::of(Day::of(NOON)));
        assert_eq!(app.store.distinct_values(&[key], NOON).await, Some(vec![2]));
    }

    #[tokio::test]
    async fn a_stream_counts_as_a_connection_only_when_it_opened() {
        let app = app_knowing(&["v0.1.3"]);
        let install = who("203.0.113.1");
        let opened = stream_writes(&app, &install, &app_at("0.1.3"), None, true, NOON).await;
        let refused = stream_writes(
            &app,
            &who("203.0.113.2"),
            &app_at("0.1.3"),
            None,
            false,
            NOON,
        )
        .await;
        let today = counted(&app, &[opened, refused].concat(), NOON).await;
        assert_eq!(today.get("app_conn"), 1);
        assert_eq!(today.get("app_conn_v_0.1.3"), 1);
        assert_eq!(
            today.get("uniq_app_day"),
            2,
            "the refused install is active too"
        );
        // A reconnection carries no start.
        assert_eq!(today.get("app_start"), 0);
    }

    /// The writes of a start whose request said `query`, from `client`, running `running`.
    async fn started(app: &App, query: &str, running: &str, client: &str) -> Vec<Write> {
        let (agent, start) = (app_at(running), start(query));
        stream_writes(app, &who(client), &agent, Some(&start), true, NOON).await
    }

    #[tokio::test]
    async fn a_start_counts_its_flags_once_checked() {
        let app = app_knowing(&["v0.1.3", "v0.1.2"]);
        let mut writes = Vec::new();
        // A new install, in Russian; an update from 0.1.2 to 0.1.3 in English; an existing install
        // that only restarted; one whose language is none of the two.
        for (query, client) in [
            ("start=1&first=1&lang=ru", "203.0.113.1"),
            ("start=1&from=0.1.2&lang=en", "203.0.113.2"),
            ("start=1&lang=ru", "203.0.113.3"),
            ("start=1&lang=de", "203.0.113.4"),
        ] {
            writes.extend(started(&app, query, "0.1.3", client).await);
        }
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("app_start"), 4);
        assert_eq!(today.get("install_new"), 1);
        assert_eq!(today.get("update_applied_0.1.2_0.1.3"), 1);
        assert_eq!(today.sum("update_applied_"), 1);
        assert_eq!(today.get("app_start_lang_ru"), 2);
        assert_eq!(today.get("app_start_lang_en"), 1);
        assert_eq!(today.get("app_start_lang_other"), 1);
        assert_eq!(today.get("app_conn"), 4, "each start opened a stream");
        assert_eq!(today.get("uniq_app_day"), 4);
    }

    #[tokio::test]
    async fn only_a_real_update_between_known_releases_counts_as_one() {
        let app = app_knowing(&["v0.1.3", "v0.1.2"]);
        let mut writes = Vec::new();
        // (the version the last start ran, the version running now)
        for (from, running) in [
            // Not older: the same version again, a step back.
            ("0.1.3", "0.1.3"),
            ("0.1.3", "0.1.2"),
            // From a release the service no longer knows, and to one it doesn't yet.
            ("0.0.9", "0.1.3"),
            ("0.1.2", "0.1.4"),
            // The app names no version of its own.
            ("0.1.2", "0.2.0-rc.1"),
        ] {
            let agent = if running.contains('-') {
                let mut headers = HeaderMap::new();
                headers.insert(
                    "user-agent",
                    format!("PoE2-Oracle/{running}").parse().unwrap(),
                );
                AppAgent::of(&headers).unwrap()
            } else {
                app_at(running)
            };
            let flags = start(&format!("start=1&from={from}"));
            writes.extend(
                stream_writes(&app, &who("203.0.113.1"), &agent, Some(&flags), true, NOON).await,
            );
        }
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("app_start"), 5);
        assert_eq!(today.get("update_applied_other_0.1.3"), 1);
        assert_eq!(today.get("update_applied_0.1.2_other"), 1);
        assert_eq!(today.sum("update_applied_"), 2, "the rest were no update");
    }

    #[tokio::test]
    async fn a_developers_start_counts_as_nothing_but_a_developers_start() {
        let app = app_knowing(&["v0.1.3"]);
        let flags = start("start=1&first=1&from=0.1.2&lang=ru&dev=1");
        let writes = stream_writes(
            &app,
            &who("203.0.113.1"),
            &app_at("0.1.3"),
            Some(&flags),
            true,
            NOON,
        )
        .await;
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("app_start_dev"), 1);
        for name in [
            "app_start",
            "app_start_nostats",
            "install_new",
            "app_conn",
            "uniq_app_day",
            "app_start_lang_ru",
            "app_conn_v_0.1.3",
            "uniq_app_day_v_0.1.3",
        ] {
            assert_eq!(today.get(name), 0, "{name}");
        }
        assert_eq!(today.sum("update_applied_"), 0);
        // Not even the week's install count.
        let key = crate::distinct::week_key(Week::of(Day::of(NOON)));
        assert_eq!(app.store.distinct_values(&[key], NOON).await, Some(vec![0]));
        // A developer's build with statistics off is a developer's start still.
        let flags = start("start=1&dev=1&nostats=1");
        let writes = stream_writes(
            &app,
            &who("203.0.113.1"),
            &app_at("0.1.3"),
            Some(&flags),
            true,
            NOON + 60,
        )
        .await;
        let today = counted(&app, &writes, NOON + 60).await;
        assert_eq!(today.get("app_start_dev"), 2);
        assert_eq!(today.get("app_start_nostats"), 0);
    }

    #[tokio::test]
    async fn a_start_with_statistics_off_counts_that_a_run_began_and_none_of_its_flags() {
        let app = app_knowing(&["v0.1.3", "v0.1.2"]);
        // Two runs with statistics off -- the app sends none of the flags, and what a client sends
        // beside `nostats` counts for nothing -- and one that left them on.
        let mut writes = Vec::new();
        for (query, client) in [
            ("start=1&nostats=1", "203.0.113.1"),
            (
                "start=1&nostats=1&first=1&from=0.1.2&lang=ru",
                "203.0.113.2",
            ),
            ("start=1&first=1&lang=ru", "203.0.113.3"),
        ] {
            writes.extend(started(&app, query, "0.1.3", client).await);
        }
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("app_start_nostats"), 2);
        // The start that left statistics on is the only one with flags, and the two sum to every start.
        assert_eq!(today.get("app_start"), 1);
        assert_eq!(today.get("install_new"), 1);
        assert_eq!(today.get("app_start_lang_ru"), 1);
        assert_eq!(today.sum("app_start_lang_"), 1);
        assert_eq!(today.sum("update_applied_"), 0);
        // The stream is the connection of the app all the same: the opened stream and the active
        // install count as they did, statistics or not.
        assert_eq!(today.get("app_conn"), 3);
        assert_eq!(today.get("uniq_app_day"), 3);
    }

    #[tokio::test]
    async fn without_a_known_release_every_version_counts_as_other() {
        let app = app_knowing(&[]);
        let writes = stream_writes(
            &app,
            &who("203.0.113.1"),
            &app_at("0.1.3"),
            None,
            true,
            NOON,
        )
        .await;
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("app_conn_v_other"), 1);
        assert_eq!(today.get("uniq_app_day_v_other"), 1);
        assert_eq!(today.get("app_conn_v_0.1.3"), 0);
    }

    #[tokio::test]
    async fn the_installer_goes_to_the_site_or_to_the_updater_and_the_tag_only_counts_for_the_site()
    {
        let app = app_knowing(&["v0.1.3"]);
        let mut writes = Vec::new();
        // Two button presses from Reddit and one from a tag nobody published, one from no tag; the
        // updater fetching the release, and once more with a tag it never has.
        for (by_updater, version, source) in [
            (false, "0.1.3", Source::in_query("from=reddit")),
            (false, "0.1.3", Source::in_query("x=1&from=reddit")),
            (false, "0.1.3", Source::in_query("from=evil")),
            (false, "0.1.3", None),
            (true, "0.1.3", None),
            (true, "0.1.3", Source::in_query("from=reddit")),
            (true, "9.9.9", None),
        ] {
            writes.extend(installer_writes(&app, by_updater, version, source, NOON).await);
        }
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("download_site"), 4);
        assert_eq!(today.get("download_site_from_reddit"), 2);
        assert_eq!(today.sum("download_site_from_"), 2);
        assert_eq!(today.get("download_update"), 3);
        assert_eq!(today.get("download_update_v_0.1.3"), 2);
        assert_eq!(today.get("download_update_v_other"), 1);
        assert_eq!(today.get("download"), 0, "the old counter is the handler's");
    }

    #[tokio::test]
    async fn a_page_counts_its_view_and_its_visitor_and_a_tagged_one_its_tag() {
        let app = app_knowing(&[]);
        let agent = "Mozilla/5.0 Firefox/130.0";
        let mut writes = Vec::new();
        // One visitor loads three pages, the last from a link tagged Reddit; another loads one.
        writes.extend(page_writes(&app, &Who::test("203.0.113.1", agent), None, NOON).await);
        writes.extend(page_writes(&app, &Who::test("203.0.113.1", agent), None, NOON + 60).await);
        writes.extend(
            page_writes(
                &app,
                &Who::test("203.0.113.1", agent),
                Some(Source::Reddit),
                NOON + 120,
            )
            .await,
        );
        writes.extend(page_writes(&app, &Who::test("203.0.113.2", agent), None, NOON + 180).await);
        let today = counted(&app, &writes, NOON).await;
        assert_eq!(today.get("page_view"), 4);
        assert_eq!(today.get("uniq_site_day"), 2);
        assert_eq!(today.get("visit_reddit"), 1);
        assert_eq!(today.get("uniq_site_day_from_reddit"), 1);
        assert_eq!(today.get("uniq_site_day_from_forum"), 0);
    }

    /// What a page adds to the day of a visitor.
    fn page(source: &'static str, lang: &'static str, new: bool) -> Visit {
        Visit {
            pages: 1,
            source,
            lang: Some(lang),
            downloaded: false,
            new,
        }
    }

    /// The rows of the day of `now` of `kind`, as (id, JSON).
    async fn rows_of(app: &App, kind: Kind, now: i64) -> Vec<(String, String)> {
        app.store.hash(&kind.key(Day::of(now)), now).await.unwrap()
    }

    #[tokio::test]
    async fn a_person_loading_pages_makes_one_row_a_day_that_sums_them() {
        let app = app_knowing(&[]);
        let visitor = "0123456789abcdef0123456789abcdef".to_owned();
        let me = person("203.0.113.1");
        // Three pages: the first from Reddit in English with no cookie yet, then two in Russian.
        for (visit, at) in [
            (page("reddit", "en", true), NOON),
            (page("direct", "ru", false), NOON + 60),
            (page("direct", "ru", false), NOON + 120),
        ] {
            page_task(&app, &me, None, Some(&(visitor.clone(), visit)), at).await;
        }
        let today = today(&app, NOON).await;
        assert_eq!(today.get("page_view"), 3);
        let rows = rows_of(&app, Kind::Site, NOON).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, visitor);
        let row: crate::rows::SiteDay = serde_json::from_str(&rows[0].1).unwrap();
        assert_eq!(
            row,
            crate::rows::SiteDay {
                pages: 3,
                source: "reddit".to_owned(),
                lang: "ru".to_owned(),
                downloaded: false,
                new: true,
            }
        );
        // The next day is a new row of the same visitor.
        page_task(
            &app,
            &me,
            None,
            Some(&(visitor.clone(), page("search", "en", false))),
            NOON + Day::SECS,
        )
        .await;
        let next = rows_of(&app, Kind::Site, NOON + Day::SECS).await;
        assert_eq!(next.len(), 1);
        let row: crate::rows::SiteDay = serde_json::from_str(&next[0].1).unwrap();
        assert_eq!(
            (row.pages, row.source.as_str(), row.new),
            (1, "search", false)
        );
        assert_eq!(rows_of(&app, Kind::Site, NOON).await.len(), 1);
    }

    #[tokio::test]
    async fn the_installer_taken_by_a_browser_with_the_cookie_marks_the_visitors_day() {
        let app = app_knowing(&["v0.1.3"]);
        let visitor = "0123456789abcdef0123456789abcdef".to_owned();
        let me = person("203.0.113.1");
        page_task(
            &app,
            &me,
            None,
            Some(&(visitor.clone(), page("youtube", "ru", true))),
            NOON,
        )
        .await;
        let download = |stat: Stat, by_updater: bool, visitor: Option<&str>| Download {
            stat,
            version: "0.1.3".to_owned(),
            by_updater,
            tag: None,
            visitor: visitor.map(|id| (id.to_owned(), "direct")),
        };
        let row = |text: &str| serde_json::from_str::<crate::rows::SiteDay>(text).unwrap();
        // Another file, the updater, or a browser without the cookie mark nobody's day.
        for sent in [
            download(Stat::UpdateDownload, false, Some(&visitor)),
            download(Stat::Download, true, Some(&visitor)),
            download(Stat::Download, false, None),
        ] {
            let who = if sent.by_updater {
                who("203.0.113.1")
            } else {
                me.clone()
            };
            download_task(&app, &who, &sent, NOON + 30).await;
        }
        assert!(!row(&rows_of(&app, Kind::Site, NOON).await[0].1).downloaded);
        // A browser with the cookie does, whatever the click's own source was: the day keeps the
        // page's, and its language.
        download_task(
            &app,
            &me,
            &download(Stat::Download, false, Some(&visitor)),
            NOON + 60,
        )
        .await;
        let rows = rows_of(&app, Kind::Site, NOON).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(
            row(&rows[0].1),
            crate::rows::SiteDay {
                pages: 1,
                source: "youtube".to_owned(),
                lang: "ru".to_owned(),
                downloaded: true,
                new: true,
            }
        );
        let today = today(&app, NOON).await;
        assert_eq!(today.get("download_site"), 2);
        // A visitor with no page that day has a row of a download alone.
        let other = "fedcba9876543210fedcba9876543210";
        download_task(
            &app,
            &person("203.0.113.9"),
            &download(Stat::Download, false, Some(other)),
            NOON + 90,
        )
        .await;
        let rows = rows_of(&app, Kind::Site, NOON).await;
        assert_eq!(rows.len(), 2);
        let alone = row(&rows.iter().find(|(id, _)| id == other).unwrap().1);
        assert_eq!(
            (alone.pages, alone.downloaded, alone.lang.as_str()),
            (0, true, "en")
        );
    }

    #[tokio::test]
    async fn an_address_makes_a_limited_number_of_new_visitor_rows_a_day() {
        let app = app_knowing(&[]);
        let me = person("203.0.113.1");
        // 500 ids from one address make rows; the 501st doesn't, though its page counts. An id
        // that has a row goes on being counted, and so does another address's.
        let id = |number: usize| format!("{number:032x}");
        for number in 0..501 {
            page_task(
                &app,
                &me,
                None,
                Some(&(id(number), page("direct", "en", true))),
                NOON,
            )
            .await;
        }
        assert_eq!(rows_of(&app, Kind::Site, NOON).await.len(), 500);
        page_task(
            &app,
            &me,
            None,
            Some(&(id(0), page("direct", "en", false))),
            NOON + 1,
        )
        .await;
        let first: crate::rows::SiteDay = serde_json::from_str(
            &rows_of(&app, Kind::Site, NOON)
                .await
                .iter()
                .find(|(field, _)| *field == id(0))
                .unwrap()
                .1,
        )
        .unwrap();
        assert_eq!(first.pages, 2);
        page_task(
            &app,
            &person("203.0.113.2"),
            None,
            Some(&(id(9999), page("direct", "en", true))),
            NOON,
        )
        .await;
        assert_eq!(rows_of(&app, Kind::Site, NOON).await.len(), 501);
        assert_eq!(today(&app, NOON).await.get("page_view"), 503);
        // Tomorrow the address has its rows again.
        page_task(
            &app,
            &me,
            None,
            Some(&(id(501), page("direct", "en", true))),
            NOON + Day::SECS,
        )
        .await;
        assert_eq!(rows_of(&app, Kind::Site, NOON + Day::SECS).await.len(), 1);
    }

    #[tokio::test]
    async fn the_owners_requests_count_as_the_owners_and_nothing_else() {
        let app = app_knowing(&["v0.1.3"]);
        owned_by(&app, "203.0.113.7").await;
        let (owner, other) = (person("203.0.113.7"), person("203.0.113.8"));
        let (owner_app, other_app) = (who("203.0.113.7"), who("203.0.113.8"));
        let visit = |id: &str| Some((id.to_owned(), page("reddit", "en", true)));
        let flags = start("start=1&first=1&lang=ru");
        let download = Download {
            stat: Stat::Download,
            version: "0.1.3".to_owned(),
            by_updater: false,
            tag: Some(Source::Reddit),
            visitor: Some(("0123456789abcdef0123456789abcdef".to_owned(), "reddit")),
        };
        // The owner loads a page, takes the installer, opens a stream with a start, checks for
        // updates and asks for the installer as the updater.
        page_task(
            &app,
            &owner,
            Some(Source::Reddit),
            visit("00000000000000000000000000000001").as_ref(),
            NOON,
        )
        .await;
        download_task(&app, &owner, &download, NOON).await;
        stream_task(
            &app,
            &owner_app,
            Some(&app_at("0.1.3")),
            Some(&flags),
            true,
            NOON,
        )
        .await;
        check_task(&app, &owner_app, &app_at("0.1.3"), NOON).await;
        let by_updater = Download {
            by_updater: true,
            visitor: None,
            ..download
        };
        download_task(&app, &owner_app, &by_updater, NOON).await;
        let counted = today(&app, NOON).await;
        assert_eq!(counted.get("owner_request"), 5);
        // Of everything else, not a count of any name: nothing for the readout, and no row.
        for (name, count) in counted.with("") {
            assert!(name == "owner_request" || count == 0, "{name}: {count}");
        }
        assert!(rows_of(&app, Kind::Site, NOON).await.is_empty());
        let week = crate::distinct::week_key(Week::of(Day::of(NOON)));
        assert_eq!(
            app.store.distinct_values(&[week], NOON).await,
            Some(vec![0])
        );

        // Another address counts as it always did.
        page_task(
            &app,
            &other,
            Some(Source::Reddit),
            visit("00000000000000000000000000000002").as_ref(),
            NOON,
        )
        .await;
        stream_task(
            &app,
            &other_app,
            Some(&app_at("0.1.3")),
            Some(&flags),
            true,
            NOON,
        )
        .await;
        let counted = today(&app, NOON).await;
        assert_eq!(counted.get("owner_request"), 5);
        assert_eq!(counted.get("page_view"), 1);
        assert_eq!(counted.get("app_start"), 1);
        assert_eq!(counted.get("event_stream"), 1);
        assert_eq!(rows_of(&app, Kind::Site, NOON).await.len(), 1);
    }

    #[tokio::test]
    async fn a_bots_page_and_download_count_as_a_bots_and_as_nothing_else() {
        let app = app_knowing(&["v0.1.3"]);
        let agents = [
            "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
            "curl/8.5.0",
            "",
        ];
        let visitor = "0123456789abcdef0123456789abcdef";
        let installer = Download {
            stat: Stat::Download,
            version: "0.1.3".to_owned(),
            by_updater: false,
            tag: Some(Source::Reddit),
            visitor: Some((visitor.to_owned(), "reddit")),
        };
        let sums = Download {
            stat: Stat::UpdateDownload,
            visitor: None,
            tag: None,
            ..installer.clone()
        };
        for (number, agent) in agents.into_iter().enumerate() {
            let bot = Who::test(&format!("203.0.113.{number}"), agent);
            page_task(
                &app,
                &bot,
                Some(Source::Reddit),
                Some(&(visitor.to_owned(), page("reddit", "en", true))),
                NOON,
            )
            .await;
            download_task(&app, &bot, &installer, NOON).await;
            download_task(&app, &bot, &sums, NOON).await;
        }
        let counted = today(&app, NOON).await;
        assert_eq!(counted.get("bot_page_view"), 3);
        assert_eq!(counted.get("bot_download"), 6);
        for (name, count) in counted.with("") {
            assert!(
                name == "bot_page_view" || name == "bot_download" || count == 0,
                "{name}: {count}"
            );
        }
        assert!(rows_of(&app, Kind::Site, NOON).await.is_empty());

        // A person, and the updater -- which is no browser either, but isn't a bot -- count.
        page_task(&app, &person("203.0.113.9"), None, None, NOON).await;
        let updater = Download {
            by_updater: true,
            visitor: None,
            ..installer.clone()
        };
        download_task(&app, &who("203.0.113.10"), &updater, NOON).await;
        download_task(&app, &who("203.0.113.10"), &sums, NOON).await;
        let counted = today(&app, NOON).await;
        assert_eq!(counted.get("page_view"), 1);
        assert_eq!(counted.get("download_update"), 1);
        assert_eq!(counted.get("update_download"), 1);
        assert_eq!(counted.get("bot_download"), 6);
    }
}
