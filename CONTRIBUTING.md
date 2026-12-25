# Contributing to PoE2 Oracle

**English** · [Русский](CONTRIBUTING.ru.md)

Thank you for helping. The most useful contributions are precise bug reports and the texts of items
the app reads wrong; code is welcome too. Everyone taking part follows the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Reporting a problem

Players report from the app or from the site: the app's report window attaches what a fix needs,
and only the maintainer reads what comes that way. The issue forms here are public, so use them only
for what you're happy to share with everyone.

1. **One problem per report.** Two unrelated bugs in one report tend to get only one of them fixed.
2. **Report from the app**, which adds what is needed: **Write to the developer** in the **Help**
   section of the settings opens the report window. Along with your text it sends the app version,
   the interface and client languages, the Windows version, the league and the interface scale. You
   can write in English or Russian; leave a contact (Telegram, Discord or email) if you'd like an
   answer.
3. **Always say** what you did, what you expected and what happened instead.
4. **For an item problem, report it from the item.** The link **report a problem** under the item
   name on the price panel, or the button **Report a problem** in the message about an item the app
   couldn't read, opens the window with the item's text attached (not recognised, wrong filters,
   wrong price). By hand: in the game, hover the item and press `Ctrl+Alt+C` (the game's advanced
   copy, the same one the app uses: it includes the mod tiers), then paste it into your report.
   Texts the app couldn't read are also kept in `%LOCALAPPDATA%\poe2-oracle\data\unparsed`.
5. **Leave Attach diagnostics on** when the problem isn't about one item (it is on by default for a
   problem, an item or a crash). The report then carries the diagnostics report: the logs of the
   current and the previous run, your settings, the item texts the app couldn't read and a summary
   of the system (Windows version, monitors, the game window's size, the game's display mode,
   language and copy key, the cached files). Your Windows user name, if it has three characters or
   more, is replaced with `%USERNAME%` in every file, and the paths of your user, Desktop, Documents
   and AppData folders with `%USERPROFILE%`, `%DESKTOP%`, `%DOCUMENTS%`, `%APPDATA%` and
   `%LOCALAPPDATA%`. To check it first, **What's inside** in the report window saves the same zip
   to your desktop and shows it in Explorer; so does **Collect report** in the **Help** section of
   the settings, as `PoE2-Oracle-report-<date>_<time>.zip`.
6. **After a crash**, the next launch opens the report window by itself, with what the app reported
   attached; say what you were doing when it closed.
7. **Without the app**, the form at https://oracle.pushka.biz/report.html (Russian:
   https://oracle.pushka.biz/ru/report.html) takes a problem or an idea, text only: mention the app
   version (Windows Settings → Apps → Installed apps shows it next to PoE2 Oracle) and your game
   client language.

Reports from the app and the site reach only the maintainer: oracle.pushka.biz files each one as an
issue in a private repository, with its diagnostics zip committed there too, and sends a Telegram
message. Issues opened in this repository are public.

**Never post** passwords, your pathofexile.com session cookie (`POESESSID`) or any other token in
reports, logs or screenshots: whoever has them can act as you on the site.

For security vulnerabilities, see [SECURITY.md](SECURITY.md).

## The code

```text
crates/
  poe2-oracle/     the app: price panel, settings, XP overlay, report window, tray icon and taskbar
                   button, updates, Win32 overlay windows, hotkeys and the game's input
  item-parser/     clipboard item text -> ParsedItem (English and Russian clients)
  stat-filters/    ParsedItem -> the trade search's filter rows (built as in Exiled Exchange 2;
                   which ones a search starts with, and their bounds, as in PoE Overlay II)
  trade-client/    trade API (leagues, catalogs, search, fetch, rate limits), the Currency Exchange
                   market from GGG's hourly exchange data, poe2scout prices
  poe2-domain/     shared item and stat types, no I/O
  item-synth/      items made from real trade listings, written as the game copies them in English
                   and Russian: a library of them that CI parses back, and the stand-in build's
                   items
  auto-update/     the live link to oracle.pushka.biz's event stream (reconnecting with backoff),
                   release and data pack checks, Ed25519-verified SHA256SUMS and the
                   SHA-256-checked download of the installer or the data pack
  oracle-protocol/ the app <-> service contract: where the service is, what a report carries, the
                   release answers and the event stream the updater reads
  oracle-data/     the game data pack: the built-in tables' data version (data-version.txt), the
                   pack's zip format, and the tool that builds a pack in CI
  oracle-web/      the oracle.pushka.biz service: site, guide, reports, update proxy, event
                   stream and daily counters
  release-sign/    signs a release's SHA256SUMS in CI
packaging/         release script, NSIS installer, data table generators (packaging/data)
docs/guide/        the user guide: English and Russian mdBooks, served by oracle-web under /guide/
site/              the landing pages and the report form, served by oracle-web
deploy/            the service's Helm values and the Docker build's workspace trim
lanes/             the Linux build container used by CI
```

The app is Windows-only. Crates without Windows code build and test on Linux too; the app crate's
Windows parts (`platform/`, `ui/`, the price check) compile only for a Windows target.

## Building on Windows

A binary that runs is built natively on Windows. You need:

- **Rust** (current stable) from [rustup](https://rustup.rs), with the MSVC toolchain
  (`stable-x86_64-pc-windows-msvc`, the default on Windows).
- **Visual Studio Build Tools** (2022 or later) with the **Desktop development with C++** workload:
  the MSVC compiler and linker, and the **Windows SDK**, which it installs by default. The SDK
  provides `fxc.exe`, with which GPUI compiles its shaders in release builds, and `rc.exe`, with
  which `crates/poe2-oracle/build.rs` embeds the icon and version into the exe.
- For the installer only: **NSIS 3** and **cargo-about**. `packaging/build-release.ps1` finds
  `makensis` on `PATH` or in Program Files and otherwise downloads the pinned NSIS 3.12 zip (checked
  against its SHA-256); it installs the pinned cargo-about itself.

```powershell
# Run from source (a debug build)
cargo run -p poe2-oracle

# Release exe: target\release\poe2-oracle.exe
cargo build -p poe2-oracle --release

# Installer, SHA256SUMS and third-party notices in target\dist
powershell -NoProfile -ExecutionPolicy Bypass -File packaging\build-release.ps1
```

Things that save time:

- Only one copy of the app runs per Windows session. If an installed copy is running, `cargo run`
  just opens that copy's settings and exits: quit the installed one first (**Quit** in its tray
  icon's menu, or **Quit the app** in its settings' **Help**).
- A debug build compiles GPUI's shaders at run time from the source checkout, so a debug exe runs
  only on the machine that built it. Give testers a release build.
- The log is `%LOCALAPPDATA%\poe2-oracle\data\logs\poe2-oracle.log`. `RUST_LOG` replaces its
  default filters (for example `RUST_LOG=debug`); with a console attached, the lines also go to
  stderr.
- `POE2_ORACLE_KEEP_ITEM_TEXTS=1` keeps the text of every checked item in `data\unparsed`, not only
  the troubled ones: handy for collecting parser fixtures. The folder keeps the newest 100 texts,
  so copy them out before checking more.
- `POE2_ORACLE_CLIENT_LOG=<file>` makes the app read that file instead of the game's `Client.txt`,
  so the XP overlay can be tested by appending lines to it. The level book's first-run read of the
  game's log (see [Debugging the XP overlay](#debugging-the-xp-overlay)) reads that file too.
- `POE2_ORACLE_PAINT_CENSUS=1` logs, every 10 seconds, how often GPUI's vsync thread waited for a
  refresh of the display or slept instead, and for how much of the time it slept; then what woke
  the UI thread, window by window: the display refreshes' asks for a paint and what the redraw
  filter did with them, the paints a gated window let through or swallowed, what opened its paints,
  and the messages taken off the thread's queue or sent from other threads, per second. For
  measuring idle cost; off, it only reads a flag.
- `POE2_ORACLE_D3D_THREADING=1` leaves the graphics driver its own threads for the app's Direct3D
  devices (GPUI's and the XP overlay's lip watcher's), which the app otherwise asks the driver not
  to run (`src/platform/d3d_threading.rs`). For comparing the idle cost of the two; the log's
  `d3d threading:` line says which one a run has.
- `POE2_ORACLE_API_BASE` is read at build time: the app then sends its reports and update checks to
  that address instead of `https://oracle.pushka.biz`, for testing against your own `oracle-web`
  (see [The web service](#the-web-service)). It must be https, without a trailing slash; a plain
  `http://` address also needs `--features oracle-protocol/dev-endpoints`.
  `packaging/build-release.ps1` refuses both, so a release always talks to oracle.pushka.biz.

### Debugging the XP overlay

The log says at `info` what the XP overlay makes of the bar's big moves: a large change it holds
(`xp: bar 0.5163 -> 0.9863 in one step: held till it lasts 20 s`), then whether it lasted
(`... lasted 20 s: taken as a gain`) or went back (`... -> back after 6 s: a misread, ignored`).
For the whole story, quit the running copy and start the app with two more variables in its
environment:

```powershell
$env:RUST_LOG = "warn,poe2_oracle=info,poe2_oracle::xp_tracker=debug"
$env:POE2_ORACLE_XP_DEBUG = "1"
& "$env:LOCALAPPDATA\Programs\PoE2 Oracle\poe2-oracle.exe"
```

- `RUST_LOG` adds, at `debug`: a line for each reading of the bar that changes the value or a
  decision (the value, the best reading, what it credited, the change held); a line for each gain
  counted; a line when the pointer comes onto the bar, whose readings are set aside while it's there
  and for a second after; and every 30 s of play a summary: the rate, the weighted gain and play
  time behind it, the play counted, the time since the last gain, whether the player is playing,
  the level and the map run. Left off, none of it costs anything.
- `POE2_ORACLE_XP_DEBUG=1` saves the bar's pixels behind each change the tracker starts holding, as a
  PNG in `%LOCALAPPDATA%\poe2-oracle\data\xp-debug`, named by the time in UTC (as in the log) and
  the values: `2026-09-28T15-16-51.672Z_0.5163_to_0.9863_read_0.9863.png` is from, to, and what
  those very pixels read as. The picture is the capture `read_fill` reads, 1536×10 at 4K: the fill
  band and the tick stems under it. The folder keeps the newest 30, and the log names each one.

**The level book.** The game's log names the level only in a level-up line: after a login the
tracker knows no level until the next one, and the 1 MB of the log's end that the app replays at
every start may hold none. The book, `%LOCALAPPDATA%\poe2-oracle\data\xp-levels.json`, fills the
gap. It is keyed by character name and holds, for each of the 20 most recent characters, the
level, where the bar stood (a fraction of the level) when it was last read with that character
known to be playing, and when that was noted. It is written at once at a level-up; soon after a
change of area, a logout or the first position a new level's bar has (never closer than 10 s to the
last write); otherwise at most once a minute while the bar's reading changes; and when the app
quits. An app ended without a word, by Windows shutting down or a crash, thus leaves the book as it
was when the character last changed area, logged out or levelled up, a minute of play behind at
worst. The replay of the log's tail at every start teaches the book only the last level each
character reached in it, and only if the book doesn't have that level: noted level-up by level-up,
the replay would pass through the lower levels and drop the entry's position at each one. A
missing or damaged file is an empty book; the player never sees an error.

- **First run.** With an empty book the app reads `Client.txt` backwards from its end, up to 64 MB,
  for each character's latest level-up line (English and Russian client) and seeds the book with
  those levels, their bar positions unknown: a level at 94 takes days, more than the 1 MB tail
  covers. `POE2_ORACLE_CLIENT_LOG` redirects this read too. To start the book over, delete
  `xp-levels.json` with the app closed: the next start reads the log again.
- **Identification.** After a start or a login, while the level is unknown, the first bar reading
  the tracker accepts as real is compared with the book's positions. Exactly one character whose
  position is within 0.003 of it (0.3% of a level) is the character: its name and level are taken.
  Otherwise, if no character in the book has a position yet (the first run), the most recent one is
  taken; otherwise the level stays unknown and the plate says `next level in`. A level-up line in
  the log always wins over the book: the rule that a party member's line isn't ours applies once
  the log has named the character, not when the book only guessed it.
- **Log lines.** At `info`, `xp: level book: …` says, once for each start or login, how
  identification went (matched one character; no bar reading in the book yet, the most recent one
  taken; matches N characters, level unknown; matches no character, level unknown), and after the
  first-run read there is `xp: level book seeded with N characters from the game log`. Neither
  names a character.

## Items made from trade listings

`crates/item-synth` writes items the way the game copies them, in English and Russian, from real
listings on the trade site, and keeps them in a library (`crates/item-synth/library`, a folder per
item: the listing from both sites, the two texts and the stat catalogs they were checked with). CI
writes every library item again and parses it back the way the app does
(`crates/item-synth/tests/library.rs`), so a change to the writer, or to the parser, that loses
something of a real item fails there. Run it from the repository root, where it keeps what it
downloads in `.tmp/item-synth`; its source's doc comment lists every option:

```sh
# A new library item: the first listing of a trade search query that it can write
cargo run -p item-synth -- order rare-ring --query @query.json

# One listing's text (a fetch result's `item`), parsed back the way the app reads it
cargo run -p item-synth -- render item.json --lang en --check

# Write and parse every library item again against the live catalogs
cargo run -p item-synth -- check
```

Each request to the trade site waits 20 seconds after the one before, and a refusal (`429`) stops
the tool: the site's limits are shared with the app and with anything else on your address.

### Trying the app on an item you don't have

A build with the `stand-in` feature takes the item from `%LOCALAPPDATA%\poe2-oracle\data\stand-in`
instead of the game's copy. `packaging/build-release.ps1` never builds it, and CI only
type-checks it:

```powershell
cargo build -p poe2-oracle --release --features stand-in
cargo run -p item-synth -- stand-in unidentified-unique-diamond --lang ru --out "$env:LOCALAPPDATA\poe2-oracle\data\stand-in" --art
```

With `item.txt` there, a price check takes it as the item under the cursor and presses no copy
keys; the rest is real: the game, the cursor's place, the panel, the searches. With `art.png` and
`place.txt` beside it (`x y width height` on one line, in physical screen pixels: an inventory cell
is 105 pixels with the game 2160 pixels high), the art is drawn over the game at that place, the
way the game draws an item in its cells. That is what the check that tells an unidentified unique
by its art reads off the screen (`src/unique_art.rs`; the log's `unique art:` line gives each
candidate's score). Put the place on empty inventory cells, hover it and press the hotkey. Delete
the files to stop; the art follows them within a second.

## Checks (what CI runs)

CI (`.github/workflows/ci.yml`) runs on Linux, in the container built from
`lanes/runner.Dockerfile` (Rust with the `x86_64-pc-windows-gnu` cross toolchain, rustfmt and
clippy, and Bun for the site's JavaScript). The windows-gnu cross build is for type-checking only;
it is not a binary to ship, and it leaves out `oracle-web`, a Linux server. To run exactly what CI
runs (Linux, macOS or WSL with Docker):

```sh
docker build -f lanes/runner.Dockerfile -t poe2-oracle-runner .
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/workspace -w /workspace \
  -e CARGO_HOME=/workspace/.ci-cargo-home -e HOME=/workspace/.ci-cargo-home \
  poe2-oracle-runner bash -c '
    set -euo pipefail
    bun install --frozen-lockfile
    bun run check
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --exclude poe2-oracle -- -D warnings
    cargo clippy -p poe2-oracle --all-targets --target x86_64-pc-windows-gnu -- -D warnings
    cargo clippy -p poe2-oracle --all-targets --target x86_64-pc-windows-gnu --features stand-in -- -D warnings
    cargo test --workspace --exclude poe2-oracle
    cargo test -p poe2-oracle --lib
    cargo build --workspace --exclude oracle-web --target x86_64-pc-windows-gnu
  '
```

`bun run check` covers the JavaScript -- the landing pages (`site/`), the guide's script
(`docs/guide/theme/guide.js`) and `packaging/render-ui.mjs` -- and with [Bun](https://bun.sh) 1.5 or
newer it runs without Docker, in a second: the format (`bun run fmt` applies it, to the pages, their
styles and data and the workflows too), the lint (`bun run lint:fix` makes its safe fixes) and the
types. The browser runs those scripts as they are, with no build step, so their types are JSDoc
comments. `oxlint.base.json` is a copy of a lint configuration that several projects share: don't
edit it, what is this project's own goes into `.oxlintrc.json`.

`.ci-cargo-home` and `target` then hold the container's cargo cache and build output; delete them
whenever you like. The maintainer runs the same container as a local "lane" (`lane exec -- cargo
...`); you don't need that setup. There Cargo's home (`/var/cache/lanes/cargo`) and the sccache
cache (`/var/cache/lanes/sccache`) are volumes of the lane machine that all its lanes share (see
`lanes/lane.toml`): a new worktree downloads no crates and takes most compiled third-party crates
from sccache. A daily timer runs `lanes/tidy.py`, which deletes the build output no build has used
for two weeks and the scratch in `.tmp/` nothing has written for a month (`.tmp/KEEP` lists what
stays).

## Code style

- `cargo fmt --all` with the default rustfmt settings, and clippy clean with `-D warnings` as CI
  runs it; for the JavaScript, `bun run check`.
- Match the code around your change. Comments say why, not what, and name the source of a fact
  (an Exiled Exchange 2 file, a live API answer and its date) when the code depends on it.
- The interface speaks English and Russian. Write new interface text in English inside `tr!("…")`
  (`tr_n!` for a count) and put its Russian in the `crates/poe2-oracle/assets/i18n/ru/*.json` file
  for that part of the app, in the wording the app already uses (a new file also goes into
  `RUSSIAN_FILES` in `i18n.rs`). `cargo test -p poe2-oracle --lib` fails on a text without its
  Russian, a Russian entry no code uses, a text in two files, or a lost `{placeholder}` or plural
  form.
- Tests go where a plausible bug would fail them. For the parser, that is a real item text copied
  from the game (`Ctrl+Alt+C`) saved under `crates/item-parser/tests/fixtures/`, plus what it must
  parse to.

## Regenerating the data tables

Some tables come from [Exiled Exchange 2](https://github.com/Kvan7/Exiled-Exchange-2) (MIT), at the
commit named in `crates/poe2-oracle/assets/data/NOTICE`, `crates/item-parser/data/NOTICE` and
`crates/stat-filters/data/NOTICE`. After a game patch or at a new league, from the repository root:

```sh
# The ways the client prints stats: crates/item-parser/data/stat-matchers-{en,ru}.tsv
python3 packaging/data/generate_stat_matchers.py <EE2>/renderer/public/data

# The item reference table (names, art, bases): crates/poe2-oracle/assets/data/item-refs.tsv
python3 packaging/data/generate_item_refs.py <EE2>/renderer/public/data <RePoE folder> \
    <game tables folder> <trade lists folder>
```

A patch's new and renamed items don't wait for EE2: the item reference table takes every name from
the game's own tables, in both languages, and adds what only the trade site lists. The game tables
are read from the patch CDN with [pathofexile-dat](https://github.com/SnosMe/poe-dat-viewer): copy
`packaging/data/game-tables.json` as `config.json` into an empty folder, set its `patch` to the
current one, and run `pathofexile-dat` there; the folder to pass is the `tables` it writes. The
trade lists folder holds four of the trade site's lists: `items-en.json`, `static.json` and
`stats.json` from `https://www.pathofexile.com/api/trade2/data/` (`items`, `static`, `stats`) and
`items-ru.json` from the same path on `ru.pathofexile.com`.

An item's picture is an address on GGG's image server with a hash only that server makes, so it can
only be copied from somewhere. The generator knows the art file each item is drawn with and takes any
known address of that file: EE2's, the exchange list's, or one from `packaging/data/item-art.txt`,
which holds those neither has, copied from the trade site's listings (a fetch result's
`item.icon`). It prints how many rows are left without a picture.

`crates/stat-filters/src/better.rs` (stats where a lower roll is better) is kept by hand from the
same stat database; its module comment says how. Don't edit the generated `.tsv` files by hand. When
you move to another EE2 commit, update the commit in those three `NOTICE` files, in `better.rs`'s
module comment and in `about.hbs`, which copies them into the third-party notices.

The price check tells an unidentified unique by its art (`src/unique_art.rs`), so a unique's art in
the item reference table must be the one the game draws now. EE2's database lags behind: GGG
redraws uniques, and for a few the database has no art or their base's.
`packaging/data/unique-art.tsv` sets those from the trade site, as a current listing of each shows
it (a fetch result's `item.icon`; poe2scout's `IconUrl` can be stale too). The generator holds every
unique's art against the files the game's own stash tab of uniques draws it with and prints those
that differ: add a line for each and regenerate the table. A unique whose art the table has wrong is
told apart poorly: its check asks which one it is instead of telling, and the log's `unique art:`
line shows its own art scoring low. So is one drawn as another unique of its base; when that other
is a name nobody has an item of, `-` for its art takes it out of the comparison.

To check the result against real items, sweep item texts from the game (a vendor, the stash, your
inventory) into one file, separated by lines starting with `####`, copy the app's cached catalogs
(`stat-catalog[-ru].json`, `static-items[-ru].json` and `items[-ru].json` from
`%LOCALAPPDATA%\poe2-oracle\cache`) into a folder, and run:

```sh
cargo run -p item-parser --example sweep -- <catalog folder> <texts file>
```

It lists every item or line it can't handle and exits non-zero if there is one.

Three tables come from the game's own data as [RePoE](https://repoe-fork.github.io/poe2/) exports it
(MIT; the data belongs to Grinding Gear Games), as named in `crates/stat-filters/data/NOTICE`,
`crates/trade-client/data/NOTICE` and `crates/poe2-oracle/assets/data/NOTICE`: the mod tiers, the
exchange item ids and the item reference table's bases, for Craft of Exile's link (its command is
above). After a game patch, download RePoE's `mods.json` and `base_items.json` into a folder, save
the English trade site's list of exchange items
(`https://www.pathofexile.com/api/trade2/data/static`) as `static.json`, and run:

```sh
# Mod tiers and the item level each needs: crates/stat-filters/data/mod-tiers.tsv
python3 packaging/data/generate_mod_tiers.py <RePoE folder> <EE2>/renderer/public/data \
    <trade lists folder>

# The trade id of each item GGG's exchange data names: crates/trade-client/data/cx-items.tsv
python3 packaging/data/generate_cx_ids.py <RePoE folder>/base_items.json static.json
```

Given a saved hour of the exchange data
(`https://web.poecdn.com/api/currency-exchange/poe2/<unix hour>`) as a third argument,
`generate_cx_ids.py` also lists the items that hour trades without a trade id. The trade site's
list can leave out items it listed before while a patch rolls out (hours before 1.0 it had no
lineage support gems and no Legacy runes): `--keep crates/trade-client/data/cx-items.tsv` keeps
their rows. The script reads only each base's `name` and `item_class` from `base_items.json`, so
before RePoE exports a new patch the same file can come from the game's own `BaseItemTypes` and
`ItemClasses`, read from the patch CDN with
[pathofexile-dat](https://github.com/SnosMe/poe-dat-viewer) (`crates/trade-client/data/NOTICE`
names the source each time).

The combinations of the game's Runeshape Combinations book, and the drawings the app reads them by
(`src/rune_book.rs`), come from the game alone: its tables, as above, and its art, which
pathofexile-dat exports with ImageMagick's `magick` on the `PATH`. Copy
`packaging/data/rune-art.json` as `config.json` into another empty folder, set its `patch`, run
`pathofexile-dat` there, and:

```sh
# The rune combinations and the runes' drawings: crates/poe2-oracle/assets/data/rune-recipes.tsv
python3 packaging/data/generate_rune_recipes.py <game tables folder> <art folder>/files
```

GGG changes combinations between patches. A row whose runes the table doesn't have gets no plate,
and the app's log names its runes.

## Game data packs

The six tables above -- `stat-matchers-en.tsv`, `stat-matchers-ru.tsv`, `mod-tiers.tsv`,
`cx-items.tsv`, `item-refs.tsv` and `rune-recipes.tsv` -- are built into the app and are also
published on their own, as a signed game data pack, so that installed apps get newer ones without
a new installer. An app
takes a pack at its next start when the pack is newer than the app's built-in tables and names no
newer app than it. A pack it can't use is deleted; a damaged one (a table changed on the disk, or
one that doesn't parse) is set aside in `%LOCALAPPDATA%\poe2-oracle\data\game-data\rejected`, and
the built-in tables stay in use.

`crates/oracle-data/data-version.txt` records the built-in tables:

- `version`: their data version, `YYYYMMDDNN`, the day they were made and that day's number from
  `01` (`2026100101`, then `2026100102` the same day). A pack replaces an app's tables only when
  its version is higher.
- `min_app`: the oldest app version whose code reads them. When a table changes in a way older
  apps can't read (a new column, a tag or value their parser doesn't know), raise it to the
  version about to be released: older apps then refuse the pack (they download it once per run,
  say why in their settings and keep their built-in tables).
- `tables`: the SHA-256 of the tables' `sha256sum` listing.

**Whenever a table changes, give it a new version.** `cargo test -p oracle-data` fails while the
tables aren't the ones recorded, and prints the digest to write; set `version` above the old one in
the same commit. A data version names one set of tables: apps compare versions only, and a tag
can't be pushed twice.

To publish a pack, for the maintainer:

1. Commit the regenerated tables with the new `data-version.txt`, push, and wait for CI to pass on
   that commit: its tests parse every table.
2. Push a tag `data-<version>` with the version `data-version.txt` names
   (`git tag data-2026100101 && git push origin data-2026100101`).
   `.github/workflows/data-release.yml` builds `PoE2-Oracle-Data-<version>.zip` and `SHA256SUMS`
   with `cargo run -p oracle-data -- build` (a job without secrets), signs `SHA256SUMS` with
   `crates/release-sign` and the `RELEASE_SIGNING_KEY` secret as `release.yml` does, and creates a
   **draft** GitHub release with the three files. The build refuses a tag whose version isn't
   `data-version.txt`'s, and tables that changed since that version was recorded.
3. Check the draft, then publish it, never as the latest release:
   `gh release edit data-<version> --draft=false --latest=false`, or leave **Set as the latest
   release** unticked on GitHub. oracle.pushka.biz serves published packs only; from then on,
   running apps with automatic updates on hear of it within about two minutes, download it (after
   an app update, if one is out too) and restart to load it once nothing holds the restart back:
   the price panel, the report window, the sign-in window, the tour or a hotkey's work.

`cargo run -p oracle-data -- build <folder>` makes the same pack by hand: the same tables give the
same bytes (entries in name order, fixed dates, one deflate backend), so a published pack can be
rebuilt and compared. An app release carries its commit's tables, so after an update the app
deletes an installed pack that isn't newer than its own tables.

## Pictures of the app

The landing pages draw the app's interface from data instead of showing screenshots. `site/ui/`
holds a component per part of the app: `panel`, `market`, `xp`, `settings`, and `hero`, which puts
three of them together. Each is drawn in HTML and CSS after the app's own widgets
(`crates/poe2-oracle/src/ui/style.rs`) and palette (`ui/theme.rs`), from
`site/ui/data/<part>.<en|ru>.json`. To show another item or other numbers, edit the JSON; when the
app's look changes, change its drawing in the same pull request.

**Every change that touches what the player sees goes with the drawings.** A new section, a new
row, a new button, a renamed word, a new app version or a new game data version: the drawings
follow the app, not the other way round, and a drawing that is out of date is a lie on the landing
page. So after such a change, in the same pull request:

- walk every drawing in `site/ui/data/` against the app it draws -- the words it shows, the rows and
  controls it has, the version and the data version it names, the sections it lists in the sidebar;
- change the drawing (or its data) to match, in both languages;
- re-render the pictures (below), and let the guide and the README show the new ones.

The README and the guide show the same drawings as images. After changing a drawing or its data,
save them again (Node 22 or newer, and Chrome or Chromium; `CHROME` points to it if it's not on
`PATH`):

```sh
node packaging/render-ui.mjs
```

Flags after it go to Chrome: on Ubuntu 23.10 or newer, which restricts the sandbox Chrome needs,
add `--no-sandbox`. It writes `docs/guide/src/images/<en|ru>/*.webp` and the social previews
`og.jpg` from `site/ui/shots.html`. The app's text face is Segoe UI, which comes with Windows and
may not be shared: render on Windows or with Segoe UI installed, or the script warns and the
pictures' text comes out in another face. The XP overlay's pictures lie on two crops of the game's
HUD, `site/ui/img/hud-flask.webp` and `hud-skill.webp` (840 px), with copies halved to 420 px,
`hud-*-420.webp`, that the site gives 1x screens and phones; replace a crop and halve its copy
too. The plates on them are the app's own
pixels, `site/ui/img/plate-flask.png` and `plate-skill.png`: after changing the plates' look, draw
them again from the app's code before running `render-ui.mjs`:

```sh
cargo run -p poe2-oracle --example plate_art -- site/ui/img
```

The picture of **General** is taller than the app's 720 px window: its data says `"height": "page"`,
which stretches the drawing to its whole page, so the **Updates** group isn't left below the
picture's edge. The other pages keep the window's size.

## The web service

`crates/oracle-web` is the service at oracle.pushka.biz. It serves the landing pages (`site/`), the
guide (`docs/guide`, a book per language) and its images; takes reports on `POST /api/v1/reports`
and passes each one on to the maintainer, as an issue in the private reports repository
(`GITHUB_REPORTS_REPO`) with its files (the diagnostics zip, the item's or crash's text) committed
there under `reports/<issue>/` and linked in a comment, and a Telegram message; serves the latest
app release and the latest data
pack, with their files, from this repository's releases (`GITHUB_REPO`: `/api/v1/releases/latest`,
`/api/v1/data/latest`, `/download/<tag>/<file>`, `/download/latest`); tells the running apps about
both over an event stream (`/api/v1/events`); hands the app the prices of the skill gems remnants
give (`/api/v1/gem-prices`, [below](#gem-prices)); and counts what the apps and the site's visitors do,
as numbers per day and, per install and visitor, as rows under random ids
([below](#what-the-service-counts)). What the app
and the service share is in `crates/oracle-protocol`: the service's address, the report, release and
event types, and the report limits (`Report::check`, which both sides run).

The service lists the repository's releases when it starts and every two minutes after, sending
GitHub the last list's ETag, so an unchanged list costs no rate limit. Of the published releases
(drafts and prereleases never count) it offers two: the app's, the `v<semver>` tag highest by
semver precedence, and the data pack, the `data-<N>` tag with the highest N; a release of one kind
never stands for the other. `GET /api/v1/events` is a Server-Sent Events stream: a `versions` event
with both versions (`{"app":"0.1.1","data":2026092601}`) as soon as the app connects and again
whenever either changes, and a `: ping` comment after 25 s of silence. One address may hold 64
streams at once and the service 4000 in all (about 23 KiB of memory each). A stream past either
gets no place, only the `versions` event with `retry: 60000`, and ends at once; the app then asks
again on its backoff, which grows to 5 min. When the service shuts down, the streams end, and the
apps reconnect. The first connection of each run carries a query, which the service counts
([below](#what-the-service-counts)).

The site's root and `/guide/` open in the reader's language: the one in the `lang` cookie, which the
language links on the site and in the guide set when clicked, or else the browser's
`Accept-Language`. `/` answers in English or redirects to `/ru/`, keeping the query, so that a
tagged link's `?from=` survives; `/guide/` redirects to `/guide/en/` or `/guide/ru/`; a page's own
address, such as `/ru/` or `/guide/en/install.html`, never redirects.

It takes its settings from the environment, all optional:

| Variable | Default | What for |
|---|---|---|
| `PORT` | `8080` | Listens on `0.0.0.0:PORT` |
| `PUBLIC_URL` | `https://oracle.pushka.biz` | The public address, no trailing slash; the release answer's download links start with it, the visitor cookie is `Secure` when it starts with `https://`, and its host is no referring site for a visitor's row |
| `SITE_DIR` | `/app/site` | The landing pages (`site/`); a `404.html` there is the 404 page |
| `GUIDE_DIR` | `/app/guide` | The built guide (`docs/guide/build.sh`): a book per language in `en/` and `ru/`, served under `/guide/en/` and `/guide/ru/`; each answers a missing page with its own `404.html` |
| `IMAGES_DIR` | `/app/images` | `docs/guide/src/images`, served under `/images/` and `/guide/images/` |
| `GITHUB_TOKEN` | — | One fine-grained token for both repositories, `GITHUB_REPO` and `GITHUB_REPORTS_REPO` (in production `mttzzz/poe2-oracle` and `mttzzz/poe2-oracle-reports`): Contents read and write, to list the releases and download their files, and to commit a report's files (its diagnostics zip, the item's or crash's text) under `reports/<issue>/` in the reports repository; Issues read and write, to file the report issues, create their labels and comment the files' links; Metadata read. GitHub gives a token's permissions on every repository it selects. Without Contents write a report's files go to Telegram instead. Unset: no issues are filed, `/api/v1/releases/latest`, `/api/v1/data/latest` and `/download` answer 503, and the event stream announces no versions |
| `GITHUB_REPO` | `mttzzz/poe2-oracle` | The repository the releases come from, `owner/name`; anything else stops the service at start with a configuration error |
| `GITHUB_REPORTS_REPO` | `GITHUB_REPO` | The repository the report issues go to, `owner/name`, checked the same way; unset or blank, `GITHUB_REPO`. `deploy/values.yaml` sets the private `mttzzz/poe2-oracle-reports`, so reports stay private while this repository is public |
| `GITHUB_API` | `https://api.github.com` | GitHub's REST API, trailing slash trimmed: every GitHub call, issues included, goes there with `GITHUB_TOKEN`. Only for a stand-in: the lane can point it at `lanes/fake-github.py` |
| `LIST_RELEASES_EVERY` | `120` | How often the releases are listed, in whole seconds; under 5 or not a whole number stops the service at start with a configuration error |
| `TELEGRAM_TOKEN`, `TELEGRAM_CHAT_ID` | — | The bot and the chat the reports go to; with either unset, nothing goes to Telegram |
| `REDIS_URL` | — | Redis for the daily counters, the rows of installs and visitors (both kept 120 days), the owner's addresses, the gem prices and the rate limits; unset, they're kept in memory and lost on a restart |
| `RUST_LOG` | `info` | The log filter; the log goes to stdout |

`oracle-web stats [--days N]` prints the counters instead of serving: every counter of today in
Moscow and of the N - 1 days before it (N from 1 to 120, the days the counters are kept; 60 unless
given), as one JSON object on stdout, today first, with the ISO weeks those days fall in, this week
first:
`{"generated_at":"2026-09-28T09:10:00Z","days":[{"day":"2026-09-28","counts":{"download":3,…}},…],"weeks":[{"week":"2026-W40","from":"2026-09-28","counts":{"uniq_app_week":44}},…]}`,
each count under its name in `Stat` (`crates/oracle-web/src/stats.rs`). The fixed counters are
always there, 0 when nothing was counted; the ones named by version (`app_conn_v_<version>`,
`download_update_v_<version>`, `uniq_app_day_v_<version>`) and `update_applied_<from>_<to>` only on
the days they are above 0, sorted by name. A new server prints 0 for every new fixed key on the days
before it was deployed: that is "not measured", not a real zero, so read the service's counters
(`page_view`, `app_conn`, `uniq_app_day`, `uniq_site_day`, `download_site`, `download_update`) as
live from the first day one of them is above 0, and the app's (`app_start`, `app_start_dev`) from
the first day one of those is; an older server prints none of the new keys and no `weeks`.
It reads `REDIS_URL` and no other variable, and logs to stderr. A bad argument or no `REDIS_URL`
exits with 2, a Redis that doesn't answer with 1. Production's counters:

```sh
kubectl --context do-fra1-main -n default exec deploy/oracle-pushka-biz -- /app/oracle-web stats --days 60
```

To run the service without sending anything, leave `GITHUB_TOKEN` and `TELEGRAM_TOKEN` unset: every
report is still checked, rate-limited and counted, then written to the log instead of sent, and
answered with id 0. Build the guide's two books with `docs/guide/build.sh` and mdBook, the version
the root `Dockerfile` pins as `MDBOOK_VERSION` (`MDBOOK` names the binary if it isn't the `mdbook`
on `PATH`); the script takes an absolute output directory. Then run the service and open
http://localhost:8080/:

```sh
docs/guide/build.sh "$PWD/target/guide"
SITE_DIR=site GUIDE_DIR=target/guide IMAGES_DIR=docs/guide/src/images cargo run -p oracle-web
```

`curl -N http://localhost:8080/api/v1/events` shows the event stream; without a token, its event
announces no versions.

A test build of the app pointed at it (`POE2_ORACLE_API_BASE`) takes release files only from under
that address's `/download/`, so set the service's `PUBLIC_URL` to the same address; a test
release's `SHA256SUMS` still has to be signed with the real release key. The maintainer's lane runs
the service the same way, dry, with `lane dev up` (`lanes/dev.sh`; `lane dev restart` after
editing the guide or the server).

The lane can also offer test releases, with no GitHub. `lanes/publish-release.py` lays a release
out as the release workflows do (its files, `SHA256SUMS` and `SHA256SUMS.sig`, checked against the
app's public key) in `.tmp/lane-dev/fake-github/releases/<tag>/`. The key's seed comes on stdin,
or with `--key-file` from a file outside the checkout, and is never written anywhere:

```sh
lane exec --on hive -- lanes/publish-release.py v0.1.1 .tmp/PoE2-Oracle-Setup-0.1.1.exe < <seed file>
lane exec --on hive -- lanes/publish-release.py data-2026092601 < <seed file>  # builds this checkout's pack
lane exec --on hive -- lanes/publish-release.py --draft v0.1.1 <installer> < <seed file>
lane exec --on hive -- lanes/publish-release.py --publish v0.1.1               # the draft goes public
```

`--on hive` keeps the command on the machine that has the key and the dev server: a worktree's lane
may live on another one, which gets neither stdin nor the files in `.tmp/`.

A `v<version>` tag needs `PoE2-Oracle-Setup-<version>.exe` among its files, and a pre-release
version is marked a pre-release. A `data-<N>` tag without files gets this checkout's pack, and its
`<N>` must be `data-version.txt`'s. Publishing a tag again replaces its release. When
`.tmp/lane-dev/fake-github/releases` exists as the dev server starts (so `lane dev restart` after
the first release), `lanes/dev.sh` runs `lanes/fake-github.py` in the dev pod as GitHub's stand-in,
with a dummy token, and the service lists it every 10 s (`GITHUB_API`, `LIST_RELEASES_EVERY`).
Reports' issues then land in `.tmp/lane-dev/fake-github/issues`, Telegram stays dry, and nothing
leaves the pod. To go back to the dry run, delete `.tmp/lane-dev/fake-github` and `lane dev
restart`.

Each guide page has the same file name in both languages, `docs/guide/src/en/<page>.md` and
`src/ru/<page>.md`, and each book lists its pages in its own `SUMMARY.md`: the language switch in
the guide's header leads to the page of the same name in the other book. The pictures stay outside
both books, in `docs/guide/src/images/<en|ru>/`; pages show them as `../images/<lang>/<name>`, which
the service serves from `IMAGES_DIR` under `/guide/images/`.

The **What's new** page (`changelog.md` in each book) is `CHANGELOG.md` or `CHANGELOG.ru.md` itself,
included by mdBook from the line `<!-- ANCHOR: releases ... -->`, which sits right under the
changelog's introduction, to `ANCHOR_END`, just above the list of version links: every section below
the introduction, `Unreleased` too, shows on the site from the next deploy; the image's guide stage
copies both changelogs next to the book for this (`Dockerfile`, `.dockerignore`). The links stay off
the page, where they would make each version's heading a link inside mdBook's own heading anchor,
which browsers break apart.

The settings' **What's new** section shows the same two files from inside the app, built in with
`include_str!` (`crates/poe2-oracle/src/changelog.rs`). It reads them between the same anchor lines:
a `## [X.Y.Z] - YYYY-MM-DD` heading is a release, a `###` heading a group of changes, and a bullet
with the lines right under it a change, in which only `**bold**`, `` `code` `` and links
(`[text](https://address)`) are marks. The app draws a link as its text, which opens the address in
the browser. Write an address that way, with a text that has no `/` in it, never bare: GPUI breaks a
line before any `/`, so an address written out splits in the middle. `Unreleased` stays out of the
app. A test fails when the two files list different versions or dates, when a release or a group is
empty, when a mark never closes, when a group holds text outside its bullets (a paragraph after a
blank line, a nested list), when an item shows an address written out or a link's text has a `/`,
and when the newest release isn't the version in `Cargo.toml` (for `0.2.0-rc.1`, `0.2.0` will do):
the commit that sets a new version also dates its section in both files.

### What the service counts

The service keeps two kinds of data, each 120 days after its Moscow day. **Counters** are numbers
per day, or per ISO week for `uniq_app_week`, with no address or id in them
(`crates/oracle-web/src/stats.rs`, Redis keys `oracle:stat:<name>:<day>`, `<week>` for the weekly
one). **Rows** are what one install or one site visitor did in a day, under a random id of its own
(`crates/oracle-web/src/rows.rs`): the Redis hashes `oracle:usage:<day>` (the numbers an install
sent for the day), `oracle:uninstall:<day>` (an install whose uninstaller said it is gone, under the
day it said so) and `oracle:site:<day>` (what a visitor did on the site that day), their fields the
ids, their values JSON rows, each hash expiring 120 days after its day. No address and no User-Agent
is in a row or beside one: in Redis an address is kept only in the rate-limit counters
(`oracle:rl:<limit>:<address>:<window>`, gone when their window ends, ten minutes or a Moscow day)
and in the owner's set (below).

The app posts its rows to `POST /api/v1/usage` and `POST /api/v1/uninstall` (`USAGE_PATH` and
`UNINSTALL_PATH` in `oracle-protocol`; `installs.rs` answers them), the site writes the visitors' as
it serves its pages (`site.rs`), and `GET /api/v1/ip` (`owners::IP_PATH`) tells a client the address
key the service holds for it. Besides `oracle-web stats`, three commands of the binary read or change
what Redis keeps instead of serving, and like `stats` they read `REDIS_URL` and no other variable,
log to stderr, and exit with 2 on a bad argument or no `REDIS_URL` and with 1 when Redis doesn't
answer. `oracle-web export [--days N]`, N as for `stats`, prints the rows, ids included, and the
counters of the same days as one JSON object,
`{"generated_at":…,"days":[{"day":…,"usage":[…],"uninstalls":[…],"site":[…]},…],"counters":{…}}`:
today in Moscow first, each day's rows sorted by id (a usage row holds `install`, `installed`,
`version`, `lang`, `game_minutes` and `counts`; an uninstall row `install`, `installed` and
`version`; a site row `visitor`, `pages`, `source`, `lang`, `downloaded` and `new`), and `counters`
exactly what `stats` prints for the same N. `oracle-web owner set <address or key>...` replaces the
owner's addresses (below), and `oracle-web gems set` takes the gem prices
([below](#gem-prices)). The long-term archive is on the maintainer's server, `hive`: `stats/` of
the private repository `poe2-oracle-launch` holds its collector, which a user timer runs every 30
minutes. It calls `oracle-web export` in the production pod and keeps the rows 13 months in a SQLite
file and, for good, the totals that hold no id.

The counters that come from requests work with every app already out, since the updater names
itself in each request it makes, `User-Agent: PoE2-Oracle/<version>`; the starts and updates need an
app release that sends the start query (below), and the rows of installs one that sends the usage
reports. What is counted is stated exactly in the guide's privacy chapter,
[What the service counts](docs/guide/src/en/privacy.md#what-the-service-counts), and the Russian
chapter, the installer's privacy page (`packaging/installer.nsi`) and the landing pages' privacy
text follow it: change them in the same commit as a counter or a field of a row.

A request from the owner's address counts none of the counters below except `owner_request`, and a
bot's page or release file none except `bot_page_view` or `bot_download` (both below).

| Counter | Counted when | Comes with |
|---|---|---|
| `download_site` | the installer is served to a person's browser, not to the updater (whose User-Agent starts with `PoE2-Oracle/`) and not to a bot: the site's button, a README link; curl and every other tool that isn't a browser count `bot_download` | a deploy |
| `download_update`, `download_update_v_<x.y.z>` | the installer is served to the updater, in total and by the release it fetches | a deploy |
| `download_site_from_<tag>` | a `download_site` whose request carried `?from=<tag>` | a deploy |
| `app_conn`, `app_conn_v_<version>` | an event stream opens for the app (a refused one doesn't count), in total and by the User-Agent's version; a developer's start is left out | a deploy |
| `page_view` | an HTML page is served with GET to a person's browser: the landing pages, the guide, the forms; not assets, `HEAD`, 404s, the guide's `toc.html` frame or a bot's load (`bot_page_view`) | a deploy |
| `update_check` | the app asks for the latest release or data pack (`GET /api/v1/releases/latest`, `/api/v1/data/latest`) with its own User-Agent; a browser asking counts nothing, which is how the landing pages name the latest version under their download buttons | a deploy |
| `uniq_app_day`, `uniq_app_week`, `uniq_app_day_v_<version>` | different installs active in a day, in an ISO week (Monday to Sunday) and by version: one that opened a stream, checked for updates or held a stream open over midnight (a stream still open is added again to the new day and week a random 0–5 minutes after each Moscow midnight) | a deploy |
| `uniq_site_day`, `uniq_site_day_from_<tag>` | different visitors that loaded an HTML page in a day, and one with `?from=<tag>` | a deploy |
| `app_start`, `app_start_lang_en`, `app_start_lang_ru`, `app_start_lang_other` | `start=1` without `nostats=1` in the start query, in total and by `lang` (the three languages sum to `app_start`); counted even when the stream is refused for capacity | an app release |
| `install_new` | `start=1&first=1` | an app release |
| `update_applied_<from>_<to>` | `start=1&from=<version>`: `from` lower than the User-Agent's version `<to>`, each a known release, else `other` | an app release |
| `app_start_dev` | `start=1&dev=1`, with `nostats=1` or without, and nothing else is counted for that request: no `app_conn`, no distinct count, no `app_start` or `app_start_nostats` (only the old `event_stream` still counts its stream) | an app release |
| `app_start_nostats` | `start=1&nostats=1`: a start with statistics off, counted in place of `app_start`, its language, `install_new` and `update_applied_<from>_<to>`; `app_start` and this sum to every start but a developer's | an app release |
| `bot_page_view` | an HTML page is served with GET to a bot (`bots::is_bot`), in place of `page_view`, a visit, a visitor and a visitor's row | a deploy |
| `bot_download` | a file of a release, the installer or any other, is served to a bot, in place of `download` and the rest of the download counters | a deploy |
| `owner_request` | a request from the owner's address that would have counted something: it counts this and nothing else | a deploy, and `owner set` |

`download` (the installer served to a browser or the updater, the site's button and the updater
together), `event_stream` (streams opened: starts and reconnections alike, refused ones not
counted), `data_download`, `update_download` (`SHA256SUMS` and its signature), `report_bug`,
`report_idea`, `report_item`, `report_crash` and `visit_<tag>` are counted as before, except where
a bot or the owner's address leaves a request out (below). The four counters added with the usage
statistics come last among the fixed ones `oracle-web stats` prints (`stats::FIXED`); for the days
before the deploy that brought them they read 0, which is "not measured".

A distinct count (`uniq_*`) is a Redis HyperLogLog sketch (`PFADD`) of the SHA-256 of a salt, the
client's address (`limits::client_key`: the right-most `X-Forwarded-For`, an IPv6 address by its
/64) and a User-Agent: for the app its product token `PoE2-Oracle` without the version, so that an
update doesn't make one install two; for the site the browser's whole User-Agent. The salt is 32
random bytes per Moscow day, and per ISO week for `uniq_app_week`, a sketch of its own, not a sum
of days; it lives in Redis until its period ends plus 2 h and is never logged, and no hash is kept
or logged. The sketches know no ids and the rows no hashes: a visitor's cookie id has nothing to do
with the hash that counts `uniq_site_day`. Names built from request data are bounded: a version
counts under its own name only when it is one of the newest 16 published releases, else `other`
(a row's `version` too); a tag only when it is one of `Source`'s nine (`reddit`, `forum`, `discord`,
`youtube`, `steam`, `wiki`, `lists`, `creators`, `article`), else nothing; a language only when `en`
or `ru`, else `other`.

The start query is on the app's first connection of a run that opens: `start=1` and, as they apply,
`first=1`, `from=<version>`, `lang=en` or `lang=ru`, and `dev=1`, in that order (`START_PARAM`,
`FIRST_PARAM`, `FROM_PARAM`, `LANG_PARAM` and `DEV_PARAM` in `oracle-protocol`). With **Send
anonymous statistics** off it is `start=1&nostats=1`, and `dev=1` for a developer's build, with none
of the rest (`NOSTATS_PARAM`): `auto_update::start::Start` picks the query at each attempt, so a
player who turns statistics off before the connection opens sends no flags. The service takes a
start with `nostats=1` for that and no more, whatever else the query holds (`agent::Start::of`): it
counts `app_start_nostats`, not `app_start`, a language, `install_new` or `update_applied_*`.
A connection that doesn't open is retried with the same query, and the reconnections after it carry
none. The service counts it only from the app's User-Agent and only with `start=1`. The app keeps
two markers in its data folder, `%LOCALAPPDATA%\poe2-oracle\data`, whether statistics are on or off:
`last-run-version`, the version of the last start the service was told about, written once the
connection has opened (absent: `first=1`, unless the install predates the marker; different from the
running version: `from=<its content>`), and `dev`, an empty file that makes the app add `dev=1`. A
developer's start counts as `app_start_dev` and as nothing else, so a test build stays out of the
numbers, and the same file keeps it out of the usage statistics, which then count and send nothing
(`start::is_dev_build`): the maintainer's install script for his dev build,
`.tmp/remote/lc/xp-install.ps1`, creates the file. With **Update automatically** off the app opens
no event stream, so no start query goes and none of what the updater's requests count (starts,
connections, update checks, active installs) is counted for it; the usage reports go all the same
while **Send anonymous statistics** is on, since they don't depend on that setting (`usage_sync`).

The installer's privacy page (`packaging/installer.nsi`) has two boxes: **Update automatically**,
the setting that keeps the app connected to the service, and **Send anonymous statistics**, which
lets the app send the usage reports and the uninstall message. When the page first shows, it presets
them from the saved `settings.json`: **Update automatically** is ticked unless the file holds
`"check_updates": false`; **Send anonymous statistics** is unticked when it holds
`"statistics": false`, ticked when it holds `"statistics": true` and, in a file from before the
setting, which holds neither, as **Update automatically** is; with no file both are ticked. The
installer looks for exactly that text, so the app keeps saving its JSON pretty-printed, one setting
to a line (tests pin both spellings). The app reads such a file the same way: `SETTINGS_VERSION` 4
(`settings.rs`, `Settings::normalized`) gives `statistics` the value of `check_updates` in a file
saved before it, so a player who turned updates off doesn't start sending by updating the app; a
file of version 4 or later keeps what the player chose. An interactive install leaves each box's
choice in a file of the data folder, `update-choice` and `statistics-choice`, containing `on` or
`off`. The app applies them once, at its next start right after it has loaded the settings
(`settings::apply_installer_choices`): each sets its setting (`check_updates`, `statistics`), saves
the settings and only then deletes its file, so a failed save leaves it for the next start; a file
that says anything else is deleted and changes nothing. A silent install, an update's or winget's,
shows no page and writes no file.

The maintainer tags the links he publishes with where they're published: `?from=` with a tag of
`Source`. A page loaded with a tag counts a visit (`visit_<tag>`) and a visitor
(`uniq_site_day_from_<tag>`); another tag, or none, counts only in `page_view` and `uniq_site_day`.
`/` redirects a Russian reader to
`/ru/` with the query, and the visit counts where the page is served, so once. The download comes
pages later than the visit, so the site's pages carry the tag along: `site/from.js`, a module on
every page of the site, and the same block in `docs/guide/theme/guide.js` keep a `from` value
matching `^[a-z0-9_-]{1,32}$` in the tab's `sessionStorage` (key `oracle-from`, gone with the tab,
no cookie) and add it to every same-origin link to `/download/latest`; with storage blocked they do
nothing. `/download/latest?from=<tag>` redirects to the file's address with `?from=<tag>` when the
tag is one of the nine, and serving the file counts `download_site_from_<tag>` beside
`download_site`.

The app's side of the usage statistics is `crates/poe2-oracle/src/usage.rs` (plain data and file
I/O, tested on every target) and `usage_sync.rs` (the Windows glue: the minute tick, the sender, the
send at quit and `--uninstalled`). Nothing is counted, made or sent unless `Settings::statistics`
is on and the build isn't a developer's. With both, the data folder holds `install.json`,
`{"id":"<UUID v4>","installed":"YYYY-MM-DD"}` (the id is made at the first run with statistics on,
kept while they are off and removed only with the folder, by **Settings and cache** in the
uninstaller; `installed` is the Moscow day of that first start or, for an install that ran before it
had an id, of the folder's creation), and `usage.json` (`Ledger`: for each of the last
`USAGE_LATE_DAYS + 1` Moscow days, the game minutes, the counts by `UsageCount::name` and the
numbers the service last took; saved at most about once a minute and at quit, and deleted when
statistics are turned off and at any launch with them off). A count is made where the action really
happens (`usage::count(UsageCount::…)`: `price_check.rs`, `ui/panel/` for the links, `ui/tour.rs`,
`usage_sync::init` for the start); `usage_sync::tick` adds a game minute once a minute while
`game_window::game_window` finds the game's window, and an XP overlay minute while its level plate
is on the screen.

A `UsageReport` (`oracle-protocol`) tells one day's totals so far: `install`, `installed`, `day`,
`version`, `lang`, `game_minutes` and `counts`. The app sends a day again whenever its numbers
differ from what the service last took (`Ledger::pending`), and the service keeps the largest of
each number, so a repeat or a late report takes nothing back. `usage_sync::send` sends the first
report 30 s after the start or after statistics are turned on (`usage::FIRST_DELAY`), then every 15
minutes while a day's numbers change (`usage::INTERVAL`), and once more when the Moscow day turns, a
moment later by the install's id (`usage::day_turn_spread`, under a minute); `usage_sync::finish`
tells what changed at quit, in 2 s at most. A 2xx answer marks the numbers taken; 400 and 413 mark
them refused for good, not sent again as they are, though what the day counts afterwards still goes;
every other answer, and a service that can't be reached, is tried again after a pause of a minute,
doubling to 15 minutes, or the `Retry-After`, up to an hour, if that is longer (`usage::answer`,
`usage::Pacer`). Turning statistics off drops the numbers not yet sent and stops the sender before
its next request. The requests go through the updater's client (`http_clients::Clients::updater`)
and carry the JSON, its content type and the client's own User-Agent, no cookie or header of the
player's; neither an id nor a number is ever logged.

The uninstaller (`packaging/installer.nsi`, the `UninstallProgram` section) starts the app with
`--uninstalled` (`launch::UNINSTALLED_ARG`) once it has closed a running copy and before it removes
any file, with `nsExec::Exec /TIMEOUT=8000` and the result dropped; it does so in a silent `/S`
uninstall (`QuietUninstallString`, winget) too, and an update never runs the old uninstaller. That
copy opens no window, claims no session and writes no log (`app::run`): `usage_sync::uninstalled`
reads the settings as the next start would, touching no file (`settings::peek`), and, only with
statistics on, an id in `install.json` and a build that isn't a developer's
(`usage::uninstall_report`), posts an `UninstallReport` (`install`, `installed`, `version`) to
`UNINSTALL_PATH`, taking 5 s at most. Settings it can't read mean "don't post".

The service takes a report in `installs.rs`: 204 when it keeps the numbers, and also when it drops
them, for the owner's address or a full day's hash, which the sender can't tell apart; 400 for a
body that breaks a rule of `UsageReport::check`, which the app runs too, or is of a day outside
`[today - USAGE_LATE_DAYS, tomorrow]` by the service's clock; 408 for a body that takes over 10 s;
413 over `MAX_USAGE_BODY_BYTES`, 8 KiB; 429 with `Retry-After` for an address over its limit
(`limits::telemetry`: 600 usage reports in ten minutes and 50,000 in a Moscow day, 100 and 1,000
uninstall messages); 503 with `Retry-After: 60` when Redis doesn't keep them. A body is read as JSON
whatever its `Content-Type`. A usage report merges into the install's row of its day in one Redis
script (`USAGE_SCRIPT`, with `InstallDay::merged` as its twin for the memory store): of each number
the largest, the latest `version` and `lang`, the earliest `installed`; `version` goes through
`Version::bound`, and a count name that isn't a `UsageCount` is dropped, so a newer app can count
more than an older service keeps. An uninstall message is one row under the day it arrives, and a
second one from the same install replaces the first. A day's hash takes `rows::MAX_ROWS` (100,000)
rows, and a report from an install new to it past that is dropped. Reports move no counter, and
nothing about them is logged with an id or an address.

A person's GET of a page that counts as a `page_view`, a 304 too, carries the visitor cookie
(`visitors.rs`): when the request has no `oracle_visitor` that holds an id, 32 lowercase hex digits,
the answer sets a new one, 128 random bits, with `Max-Age=34214400` (396 days), `Path=/`,
`HttpOnly`, `SameSite=Lax` and, when `PUBLIC_URL` starts with `https://` (the pod itself speaks
plain http behind the gateway), `Secure`. A HEAD, a file, a 404, a redirect, the guide's `toc.html`
and a bot get none. That GET also adds to the visitor's row of the day (`rows::SiteDay`): `pages`,
summed; `source`, that of the day's first page; `lang`, `en` or `ru`, that of the last page, told by
the page's address (`/ru/` and the Russian book) and not by the browser's language (`page_language`
in `site.rs`); `downloaded`, set when a browser that carries the cookie takes the installer; and
`new`, set when a request of the day came with no usable cookie. A visitor new to the day takes a
place in the hash (`rows::MAX_ROWS`) and one of the 500 new rows an address may make in a day
(`limits::new_visitors`, counted inside `VISIT_SCRIPT` so that a forged cookie doesn't get around
it); past either, the day's counters still count the visit and no row is made.

A row's `source` is the tag of the link when the page's query has a `from=` that is one of
`Source`'s nine (`Source::in_query`); else the group of the site `Referer` names
(`referrers::Group::of`): `search` (a host with a `google`, `bing`, `yandex`, `duckduckgo`, `ecosia`
or `yahoo` label that isn't the last), `reddit`, `github`, `youtube`, `discord`, `poe_forum`
(pathofexile.com), `steam`, `twitch`, `x`, `telegram` or `vk`, each from a fixed list of domains,
else `other`; else `direct`, which is also what a referrer on the service's own host (`PUBLIC_URL`'s
and the request's `Host`) gives. Only the host of `Referer` is read, to pick the group.

`bots::is_bot` tells a bot by its User-Agent: an empty one; one that holds, anywhere, a name of its
list (crawlers and link previewers such as `bot`, `crawl`, `spider` and `preview`; HTTP libraries
and tools such as `curl`, `wget`, `python`, `go-http-client` and `okhttp`; headless browsers;
monitors; scanners), the make of phone `cubot` excused; or one that starts with neither `Mozilla/`
nor `Opera/`, which every browser's does. The app's User-Agent is never a bot's (`Who::bot`). A
bot's page or release file counts `bot_page_view` or `bot_download` and nothing else, and gets no
cookie: no page view, visit, visitor, row or download of any kind. A User-Agent is whatever its
sender writes, so this tells honest tools from browsers and no more: a script that dresses as
Firefox is a visitor.

The maintainer's own requests are left out of every count, and the code calls him the owner: his
testing would otherwise be the busiest user there is. Which address is his changes with his
connection, so the service doesn't take it from its configuration.
`oracle-web owner set <address or key>...` replaces the Redis set `oracle:owner:ips` (`owners.rs`)
with the keys it is given, in one transaction, and gives it a time to live of 7 days
(`owners::KEEP_SECS`): a `hive` that stops telling leaves the owner counted again rather than a
stranger left out for good. A key is what `limits::client_key` gives, an IPv4 address or an IPv6
address's /64; the command takes an address, or a key as `GET /api/v1/ip` prints it (`203.0.113.9`,
`2001:db8:1:2::/64`), and exits with 2 on anything else. The collector on `hive`
(`stats/collect.py`) learns the address from `/api/v1/ip` (from api.ipify.org when that fails) and
runs `owner set` in the production pod on every run, every 30 minutes, which keeps the entry fresh.
The service reads the set through a cache of 60 s (`owners::CACHE_SECS`), goes on with the last set
it read when Redis can't be read, and takes nobody for the owner before its first read. A request
from these keys counts one `owner_request`, in place of whatever it would have counted: streams,
update checks, pages, downloads, reports (which are still passed on) and usage and uninstall reports
(dropped with a 204). His pages still carry the cookie, and a stream he leaves open over midnight
isn't added to the new day. `GET /api/v1/ip` counts nothing, not even as his.

### Gem prices

The Currency Exchange doesn't trade cut skill gems and no price site lists them: what one costs shows
only in the trade site's listings, and the site allows a client that isn't signed in few requests. So
the maintainer's server asks it once a day, one request every 30 s, about every skill gem a remnant
of an Expedition gives (its name and the reward's level) in the first league of the site's list and
in that league's hardcore twin, and hands the service the answers, so that no player's request limit
is spent on them. A gem's price is the asking price of the fifth cheapest seller, or of the middle one
of fewer (`GemPrice` in `oracle-protocol` says what each field holds).

`oracle-web gems set` (`gems.rs`) reads one `GemPrices` document as JSON from stdin and keeps it, as
it came, in Redis under `oracle:gems` for 14 days (`gems::KEEP_SECS`): a server that stops gathering
leaves the app without gem prices rather than with ever older ones. It takes a document with at least
one price, every price a positive number and `gathered` no more than an hour ahead, prints what it
holds in one line, and exits with 2 on anything else, as on another argument or no `REDIS_URL`, and
with 1 when Redis doesn't take it. `GET /api/v1/gem-prices` (`GEM_PRICES_PATH`) answers the document
with a strong `ETag` and `Cache-Control: no-cache`, `304` to a request that names that `ETag` in
`If-None-Match`, and 503 while there is none. The service reads it through a cache of 60 s
(`gems::CACHE_SECS`) and goes on with the last one it read when Redis can't be read. Nothing about it
is counted.

### Deploying the service

`.github/workflows/deploy.yml` deploys on a push to `main` that touches the service's crates,
`site/`, `docs/guide/`, the `Dockerfile` or `.dockerignore`, `deploy/`, `Cargo.toml`, `Cargo.lock`
or the workflow itself, and by hand (workflow_dispatch). It builds the root `Dockerfile`
(`oracle-web` in a workspace trimmed to the two crates it needs by `deploy/trim-workspace.sh`, so
the app's GPUI dependency isn't fetched; the guide with the pinned mdBook; `site/` and the guide's
images; on a distroless image) and rolls it out through the shared deploy workflow as the Helm
release `oracle-pushka-biz` on the DigitalOcean cluster (`deploy/values.yaml`: one replica, port
8080, probe `/healthz`, and the two repositories, `GITHUB_REPO` and `GITHUB_REPORTS_REPO`). The
service's secrets (`GITHUB_TOKEN`, `TELEGRAM_TOKEN`, `TELEGRAM_CHAT_ID`, `REDIS_URL`) live in
Infisical, project `oracle-pushka-biz`, environment `prod`, which syncs them into the Kubernetes
Secret `oracle-pushka-biz-env-secret`; the workflow's own secrets (the registry, the Helm
repository, DigitalOcean, the Telegram note) are this repository's Actions secrets.

## Dependencies and licenses

Every dependency must be under a license listed in `about.toml`: cargo-about fails, and with it the
release build, on anything else. Check a new dependency with cargo-about (its binary needs the
`cli` feature):

```sh
cargo install cargo-about --version 0.9.2 --locked --features cli
cargo about generate -m crates/poe2-oracle/Cargo.toml about.hbs -o target/THIRD-PARTY-NOTICES.html
```

## Pull requests

Open an issue first, or write to the maintainer from the app (**Write to the developer** in the
**Help** section of its settings), for anything bigger than a small fix, so the approach can be
agreed before you spend time on it. Then:

- [ ] One change per pull request.
- [ ] `bun run check`, `cargo fmt`, clippy and the tests pass as in [Checks](#checks-what-ci-runs).
- [ ] New behaviour is covered by a test where a plausible bug would fail it.
- [ ] Changes to the panel or the overlays were tried in the game on Windows; visible changes come
      with a screenshot, and the drawings in `site/ui` follow them.
- [ ] Data tables were regenerated with the scripts, not edited by hand, and
      `crates/oracle-data/data-version.txt` gives them a new version.
- [ ] A new dependency's license is accepted by `about.toml`.
- [ ] `CHANGELOG.md` and `CHANGELOG.ru.md` have a line under `Unreleased` for a change players will
      notice.

## Releases

For the maintainer:

1. Set the new version in the root `Cargo.toml` (`[workspace.package] version`) and commit it
   together with the `Cargo.lock` the next cargo command updates: the release build runs with
   `--locked`.
2. Date the version's heading in `CHANGELOG.md` and `CHANGELOG.ru.md`, keeping its form,
   `## [<version>] - <date>`: `release.yml` takes the release notes from that section. Add its link
   on top of the list at the end of each file, `[<version>]:
   https://github.com/mttzzz/poe2-oracle/releases/tag/v<version>`, which makes the heading a link
   on GitHub.
3. Push a tag `v<version>`. `.github/workflows/release.yml` builds the installer on Windows with
   `packaging/build-release.ps1` (a job without secrets), signs `SHA256SUMS` on Ubuntu with
   `crates/release-sign` and the `RELEASE_SIGNING_KEY` secret, checks that signature against the
   app's public key, and creates a **draft** GitHub release with the installer, `SHA256SUMS` and
   `SHA256SUMS.sig`.
4. Test the draft's installer, then publish the release by hand. oracle.pushka.biz serves only
   published releases, so from then on the app offers it as the latest version and the site's
   download button gives its installer.

A tag with a pre-release suffix (`v0.2.0-rc.1`) becomes a pre-release, which the app never offers.
Game data packs are released on their own, with a `data-<version>` tag: see
[Game data packs](#game-data-packs).

`RELEASE_SIGNING_KEY` is the standard base64 of the 32-byte Ed25519 seed: one line, 44 characters,
kept as a GitHub Actions secret. Its public key, `crates/auto-update/release-signing-key.pub`, is
compiled into the app, which installs an update only if `SHA256SUMS.sig` checks out against it.
`packaging/build-release.ps1` run by hand signs too when `RELEASE_SIGNING_KEY` is set, and
otherwise warns that the release is unsigned. `cargo run -p release-sign -- keygen <secret file>`
makes a new key pair: it writes the seed to a new file and prints only the public key.
`sign <SHA256SUMS> [<out.sig>]` (the key from `RELEASE_SIGNING_KEY`, or `--key-file <file>`) and
`verify <SHA256SUMS> <sig> <public key>` work by hand too.

## License

PoE2 Oracle is licensed under either of the [MIT License](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the
work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.
