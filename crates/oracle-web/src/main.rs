//! The `oracle-web` binary: the configuration from the environment ([`oracle_web::Config`]),
//! logs to stdout filtered by `RUST_LOG` (`info` when unset), the open-file limit raised, and the
//! service until SIGTERM. Four commands read or change what the service keeps in its Redis
//! instead of serving, each with its log on stderr: `oracle-web stats [--days N]` prints the
//! counters ([`print_stats`]), `oracle-web export [--days N]` the counters and the raw rows
//! ([`print_export`]), `oracle-web owner set <key>...` tells the service which addresses are
//! the owner's ([`set_owner`]), and `oracle-web gems set` hands it the gem prices
//! ([`set_gems`]).

use std::ffi::OsString;
use std::io::{IsTerminal as _, Write as _};
use std::process::ExitCode;

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

/// The days `stats` and `export` read unless `--days` says otherwise, and the most they may say:
/// the counters and the rows are kept 120 days.
const STATS_DAYS: u32 = 60;
const STATS_DAYS_AT_MOST: u32 = 120;

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    let command = command.as_deref().and_then(|command| command.to_str());
    let log = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false);
    if matches!(command, Some("stats" | "export" | "owner" | "gems")) {
        // stdout carries the output alone.
        log.with_ansi(std::io::stderr().is_terminal())
            .with_writer(std::io::stderr)
            .init();
        return match command {
            Some("stats") => print_stats(args).await,
            Some("export") => print_export(args).await,
            Some("owner") => set_owner(args).await,
            _ => set_gems(args).await,
        };
    }
    log.with_ansi(std::io::stdout().is_terminal()).init();
    raise_open_files();
    let config = match oracle_web::Config::from_env() {
        Ok(config) => config,
        Err(problem) => {
            error!(%problem, "bad configuration");
            return ExitCode::FAILURE;
        }
    };
    match oracle_web::run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            error!(%problem, "the service stopped");
            ExitCode::FAILURE
        }
    }
}

/// `oracle-web stats [--days N]`: every counter of today in Moscow and of the N - 1 days before
/// it, and the weekly counts of the weeks they touch, N from 1 to [`STATS_DAYS_AT_MOST`]
/// ([`STATS_DAYS`] unless given), read from the Redis at `REDIS_URL` and printed to stdout as one
/// JSON object ([`oracle_web::Readout`]); the log goes to stderr. It starts no server and reads no
/// other variable. A bad argument or no `REDIS_URL` exits with 2, a Redis that doesn't answer
/// with 1.
async fn print_stats(args: impl Iterator<Item = OsString>) -> ExitCode {
    let days = match days_given("stats", args) {
        Ok(days) => days,
        Err(code) => return code,
    };
    let store = match connect("stats", "the counters are in the service's Redis") {
        Ok(store) => store,
        Err(code) => return code,
    };
    let Some(readout) = oracle_web::read_stats(&store, days).await else {
        eprintln!("oracle-web stats: Redis didn't answer");
        return ExitCode::FAILURE;
    };
    print_json("stats", &readout)
}

/// `oracle-web export [--days N]`: the raw rows of today in Moscow and of the N - 1 days before it
/// -- what each install reported, the uninstalls, what each site visitor did -- and `counters`,
/// exactly what `stats` prints for the same N ([`oracle_web::Export`]), as one JSON object on
/// stdout; the log goes to stderr. Arguments, variables and exit codes as for `stats`.
async fn print_export(args: impl Iterator<Item = OsString>) -> ExitCode {
    let days = match days_given("export", args) {
        Ok(days) => days,
        Err(code) => return code,
    };
    let store = match connect(
        "export",
        "the rows and the counters are in the service's Redis",
    ) {
        Ok(store) => store,
        Err(code) => return code,
    };
    let Some(export) = oracle_web::read_export(&store, days).await else {
        eprintln!("oracle-web export: Redis didn't answer");
        return ExitCode::FAILURE;
    };
    print_json("export", &export)
}

/// `oracle-web owner set <key>...`: makes the keys the owner's addresses, whatever the service
/// held before, for seven days -- the hive repeats it to keep them. A key is an address, or the
/// key `GET /api/v1/ip` answers (`203.0.113.9`, `2001:db8:1:2::/64`); an IPv6 address stands for
/// its /64. Prints the keys it stored, one to a line. No key, or one that is none, or no
/// `REDIS_URL`, exits with 2; a Redis that doesn't take them with 1.
async fn set_owner(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    const USAGE: &str = "usage: oracle-web owner set <address or key>...";
    if args.next().is_none_or(|word| word != "set") {
        eprintln!("oracle-web owner: {USAGE}");
        return ExitCode::from(2);
    }
    let mut keys = Vec::new();
    for arg in args {
        let Some(key) = arg.to_str().and_then(oracle_web::owner_key) else {
            eprintln!(
                "oracle-web owner: {} is no address or key; {USAGE}",
                arg.to_string_lossy()
            );
            return ExitCode::from(2);
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        eprintln!("oracle-web owner: {USAGE}");
        return ExitCode::from(2);
    }
    let store = match connect(
        "owner",
        "the owner's addresses are kept in the service's Redis",
    ) {
        Ok(store) => store,
        Err(code) => return code,
    };
    if !oracle_web::set_owners(&store, &keys).await {
        eprintln!("oracle-web owner: Redis didn't take the keys");
        return ExitCode::FAILURE;
    }
    let mut out = std::io::stdout().lock();
    let printed = keys.iter().try_for_each(|key| writeln!(out, "{key}"));
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("oracle-web owner: {problem}");
            ExitCode::FAILURE
        }
    }
}

/// `oracle-web gems set`: reads the gem prices from stdin, one `GemPrices` as JSON, and makes them
/// what `GET /api/v1/gem-prices` answers, for fourteen days; the maintainer's server gathers them
/// once a day. Prints what it stored, in one line. Another argument, a document it can't hand out,
/// or no `REDIS_URL` exits with 2; a Redis that doesn't take it with 1.
async fn set_gems(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    const USAGE: &str = "usage: oracle-web gems set < gem-prices.json";
    if args.next().is_none_or(|word| word != "set") || args.next().is_some() {
        eprintln!("oracle-web gems: {USAGE}");
        return ExitCode::from(2);
    }
    let json = match std::io::read_to_string(std::io::stdin()) {
        Ok(json) => json,
        Err(problem) => {
            eprintln!("oracle-web gems: stdin: {problem}; {USAGE}");
            return ExitCode::from(2);
        }
    };
    let held = match oracle_web::check_gem_prices(&json) {
        Ok(held) => held,
        Err(problem) => {
            eprintln!("oracle-web gems: {problem}; {USAGE}");
            return ExitCode::from(2);
        }
    };
    let store = match connect("gems", "the gem prices are kept in the service's Redis") {
        Ok(store) => store,
        Err(code) => return code,
    };
    if !oracle_web::set_gem_prices(&store, json.trim()).await {
        eprintln!("oracle-web gems: Redis didn't take the prices");
        return ExitCode::FAILURE;
    }
    match writeln!(std::io::stdout().lock(), "{held}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("oracle-web gems: {problem}");
            ExitCode::FAILURE
        }
    }
}

/// The days `--days` asks `command` for, or [`STATS_DAYS`]; the exit code of a bad argument.
fn days_given(command: &str, mut args: impl Iterator<Item = OsString>) -> Result<u32, ExitCode> {
    let mut days = STATS_DAYS;
    while let Some(arg) = args.next() {
        if arg != "--days" {
            eprintln!(
                "oracle-web {command}: unknown argument {}; usage: oracle-web {command} [--days N]",
                arg.to_string_lossy()
            );
            return Err(ExitCode::from(2));
        }
        let Some(given) = args
            .next()
            .and_then(|given| given.to_str()?.parse::<u32>().ok())
            .filter(|given| (1..=STATS_DAYS_AT_MOST).contains(given))
        else {
            eprintln!(
                "oracle-web {command}: --days takes a whole number of days from 1 to {STATS_DAYS_AT_MOST}"
            );
            return Err(ExitCode::from(2));
        };
        days = given;
    }
    Ok(days)
}

/// The store at `REDIS_URL` for `command`, which `kept` explains the need of; the exit code of a
/// missing or bad address. Blank counts as unset, as for the service.
fn connect(command: &str, kept: &str) -> Result<oracle_web::Store, ExitCode> {
    let Some(url) = std::env::var("REDIS_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
    else {
        eprintln!("oracle-web {command}: REDIS_URL isn't set; {kept}");
        return Err(ExitCode::from(2));
    };
    oracle_web::Store::redis(&url).map_err(|problem| {
        eprintln!("oracle-web {command}: REDIS_URL isn't a Redis address: {problem}");
        ExitCode::from(2)
    })
}

/// `value` as one line of JSON on stdout.
fn print_json(command: &str, value: &impl serde::Serialize) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let printed = serde_json::to_writer(&mut out, value)
        .map_err(std::io::Error::from)
        .and_then(|()| writeln!(out));
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("oracle-web {command}: {problem}");
            ExitCode::FAILURE
        }
    }
}

/// Raises the soft limit on open files to the hard one, as Go programs do by themselves: every
/// event stream holds a socket, and a container can start with a soft limit of 1024 under a hard
/// one of 524288, as the dev lane's pods do.
fn raise_open_files() {
    let limit = getrlimit(Resource::Nofile);
    if limit.current == limit.maximum {
        return;
    }
    let show = |files: Option<u64>| {
        files.map_or_else(|| "unlimited".to_owned(), |files| files.to_string())
    };
    let raised = Rlimit {
        current: limit.maximum,
        maximum: limit.maximum,
    };
    match setrlimit(Resource::Nofile, raised) {
        Ok(()) => info!(
            from = %show(limit.current),
            to = %show(limit.maximum),
            "raised the open-file limit"
        ),
        Err(error) => {
            warn!(%error, limit = %show(limit.current), "couldn't raise the open-file limit")
        }
    }
}
