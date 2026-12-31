# PoE2 Oracle — rules for the agent

General agent rules are in `~/.omp/agent/AGENTS.md`, lanes in the `lanes` skill: project work only through `lane exec -- …`. How the code, checks, game data, service and releases are organized is in [CONTRIBUTING.md](CONTRIBUTING.md) ([по-русски](CONTRIBUTING.ru.md)). This file holds only what an agent needs beyond that. The event journal is kept in [docs/journal.md](docs/journal.md). Always call the program by its full name, «PoE2 Oracle» (Oracle alone is also a Druid class in the game).

## Project parameters

| | |
| --- | --- |
| repo | `mttzzz/poe2-oracle`, **public**: put nothing personal in git — no addresses, accounts, correspondence, or player or owner data |
| reports | player reports are issues of the private `mttzzz/poe2-oracle-reports` (label `from-app`); report files are in its `reports/<n>/` |
| service | oracle.pushka.biz is `crates/oracle-web`; a push to main deploys it (workflow «Deploy oracle.pushka.biz», with a path filter) |
| sentry | no project |
| checks | **do not push without them**, there is no git hook. JavaScript (`site/`, `docs/guide/theme/guide.js`, `packaging/render-ui.mjs`): `lane exec -- bun run check` — that is `fmt:check`, `lint` and `typecheck`; to fix, `bun run fmt` and `bun run lint:fix`. Rust, as in CI (`.github/workflows/ci.yml`), in a lane: `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --exclude poe2-oracle -- -D warnings`; `cargo clippy -p poe2-oracle --all-targets --target x86_64-pc-windows-gnu -- -D warnings` and the same with `--features stand-in`; `cargo test --workspace --exclude poe2-oracle`; `cargo test -p poe2-oracle --lib`. Windows-only code (for example, `price_check.rs`): `cargo check -p poe2-oracle --tests --target x86_64-pc-windows-gnu` |
| runner | `lanes/runner.Dockerfile`: Rust with mingw for windows-gnu, builds through sccache, and Bun for the site's JavaScript. It has no `node` and no Segoe UI font, so pictures are rendered on the host. `lane exec -- bash -lc` loses cargo from PATH: use `bash -c` |
| place | an agent's copy lives where there is room, sometimes on the second machine (skill `lanes`, «Где живёт копия»). From any copy, only as `lane exec --on hive -- …`: `release-sign` and `lanes/publish-release.py` (the key's seed comes on stdin), whatever reads or writes data in `.tmp` (release drafts, data packs and tables, captures of the remnant's book), the guide's build, a build whose file is needed here (an exe for the VM), and the icons of `packaging/icon/`. The dev server (`lane dev up`) is always on hive anyway. The commands of the checks row need no mark; the heavy ones go from the main checkout as `lane exec --on us -- …`. Documentation doesn't travel to the second machine, but `CHANGELOG*.md` (compiled into the app) and `docs/guide/theme/` (checked by `bun run check`) have to |
| stats | dashboard at http://oracle.internal (LAN only); code is in `stats/` of the private `poe2-oracle-launch`; units `poe2-stats-serve` and `poe2-stats-collect` |
| tidy | `systemd/poe2-oracle-tidy.*` → `lanes/tidy.py`, daily at 02:40 UTC |

## Owner

- Send him project messages with `tg notify -m` from this project's session (the session's topic in Telegram), not to the TUI feed. A reply from Telegram arrives in the session. Ask him only about truly difficult things: with the `ask` form plus a short message in the same topic saying that a question is waiting (he rarely opens the TUI).
- Push at once what rolls out nothing: ask `push-starts` after the commit. A push that deploys the service, a tag and a release need his permission. There is a standing permission: release fixes from player feedback and game data packs (11.12.2026), and fixes of the app's errors you find yourself (30.12.2026), without asking, following the full release procedure (below), and report the result to him. So is a small request of a player that changes nothing for those who don't use it (30.12.2026). Other new features and changes of how something looks or works are not fixes: ask.
- To people on his behalf (Telegram, Steam, GitHub, mail) — only text agreed with him. In Telegram he answers himself. Promotion and mailings are closed: the launch campaign on 23.11.2026, letters to streamers on 11.12.2026. Without his explicit word, do not resume them and do not write to anyone. Never send cold messages from his personal accounts.
- Builds and checks on his PC only while he is not playing. After a check, restore the installed program and remove the build. Do not install a release draft for him by hand: his program updates itself.
- Do not print binary content to the feed (base64 from `fs_read` turns into a wall of text).

## Owner's decisions (do not revisit without his word)

- The price model and the market collector are a dead end, removed 31.10.2026. Price is searched with stat filters with checkboxes.
- A batch of waystones past the trade site's limits: 1.1.10 is enough (31.12.2026). Neither answering a map from listings already loaded nor a queue that prices held checks behind the player is wanted; the numbers are in the journal.
- There is no code signing and there will be none for now: SignPath refused twice, other authorities are unavailable. Do not raise the topic, do not suggest Microsoft Store.
- WinGet: a PR for a new version to `microsoft/winget-pkgs` only at his request (templates in `packaging/winget/`).
- Do not release empty versions with no changes.

## Player reports

- Fix the player's bug itself, not only the report pipeline. Build the regression test from the report's text and make sure it fails on the old code.
- Order: fix → release → only then close the issue with a comment in Russian, «Исправлено в X.Y.Z», with a link to the release.
- `gh` reads `reports/<n>/` of the private repository. `diagnostics-N.zip` contains `summary.txt` (the last parse error) and `unparsed/` (rejected item texts).

## App release (supplement to the Releases section in CONTRIBUTING)

1. Checks as in CI. The version in `Cargo.toml` together with `Cargo.lock`, sections in `CHANGELOG.md` and `CHANGELOG.ru.md`, the guide in both languages.
2. Pictures — per the Pictures of the app section: `app_version` in `site/ui/data/settings{,.regexes}.{en,ru}.json`, re-render on the hive host with `CHROME=$HOME/.cache/ms-playwright/chromium-<N>/chrome-linux64/chrome node packaging/render-ui.mjs --no-sandbox`. If a picture differs only by noise after re-rendering (usually `og.jpg`, `market`, `xp-overlay`), restore it from git.
3. Push main, wait for its CI to be green, then push the tag `v<version>`. The draft takes about 20 minutes to build.
4. Check the draft: `sha256sum -c SHA256SUMS`; `lane exec --on hive -- cargo run -p release-sign -- verify SHA256SUMS SHA256SUMS.sig <key>`, where the key is the contents of `crates/auto-update/release-signing-key.pub`, not its path; FileVersion and ProductVersion inside the installer.
5. Smoke test on a clean Win11 VM on hive: install the previous version, update it the same way the program does, check the log (no WARN beyond the expected ones, no ERROR, no panic), uninstall. The VMs belong to the pushka-vpn test bench (`~/projects/pushka-vpn/scripts/vm-win.sh`): borrow `win11c`, the one its release gate leaves alone, write its session a line before the start, take `flock` on `/tmp/pushka-vm-win11c.lock`, and stop the VM when done. Run commands where vm-win.sh calls sudo itself (`reset-clean`, `stop`) from omp as `sudo -n -u mttzzz env HOME=… XDG_RUNTIME_DIR=… DBUS_SESSION_BUS_ADDRESS=… PATH=… vm-win.sh <VM> <command>`, otherwise `no_new_privs` gets in the way. The scenario and scripts of the previous smoke test are in `.tmp/vm-smoke-<version>/`; `smoke.sh` there runs all of it in five minutes.
6. `gh release edit v<version> --draft=false --latest`. Within seconds oracle.pushka.biz serves the release and the owner's program updates itself: «updated to version X» appears in `%LOCALAPPDATA%\poe2-oracle\data\logs\poe2-oracle.log`.

## Game data packs (supplement to the Game data packs section)

- Set the number `YYYYMMDDNN` from the commit date in UTC. A new data version changes the «game data …» caption on the settings picture (`site/ui/data/settings.{en,ru}.json`): `settings.webp` must be re-rendered.
- Check the draft: `sha256sum -c`, the signature, and the archive must match `lane exec --on hive -- cargo run -p oracle-data --release --locked -- build <folder> --version <N>` byte for byte. Publish with `--latest=false`. For about two minutes, until the service picks the pack up, `/api/v1/data/latest` answers 503; then the owner's app logs "updated to game data N".
- Do not wait for Exiled Exchange 2: names in both languages, new bases, gems and mod lines come from the game's tables and the trade site's lists (the generators do this themselves). Only pictures and unusual line forms are needed from EE2.
- The generators are in `packaging/data/` (section Regenerating the data tables). Their inputs are in `.tmp`, so run them as `lane exec --on hive -- …`. After a change to a generator, the old inputs must give the old table byte for byte.
- An update of Exiled Exchange 2's data: judge every changed line form by the game's own stat descriptions, and parse every kept item and every form with both tables before the commit; nothing real may stop being read. The tools and the steps are in `.tmp/datapack-1.0/README.md`.
- A game hotfix is not yet a reason to release a pack: check the contents first. For RePoE, the blob sha of the files `data/mods.json` and `data/base_items.json` in `repoe-fork/poe2` (branch master); for the game's tables, an export from the CDN (skill `poe2-dat-table-export`).
- Item classes: re-pin `crates/item-parser/tests/fixtures/itemclasses.tsv` and `categories::ITEM_CLASSES` to the full dump of every major patch. Names that earlier clients printed go in `categories::EARLIER_CLASSES`.
- Art of uniques not yet in the Exiled Exchange 2 database goes in `packaging/data/unique-art.tsv`, and only if the file in the link matches this unique's art in the game files (UniqueStashLayout → ItemVisualIdentity). A link to the art cannot be assembled without GGG: the server checks the hash in it.

## Network

- hive and the owner's PC reach the internet from one address, so they share the trade site's limits with his program. From hive, only single requests to the trade API; get lists and art from poe2scout or from the game files. There is one exception: the nightly gem price collector for the price plates of a remnant's book — `stats/gem_prices.py` of the private `poe2-oracle-launch`, unit `poe2-gem-prices`. It sends one request every 30 seconds and stops if the owner is playing.
- The trade site counts a request without its cookie as a new visitor: it takes about 25 of those at once from one address and two a minute more, then answers 429 without `x-rate-limit` headers and with ten minutes to wait. It's not an IP ban, don't call it one. A script that asks the site more than a few times keeps the cookie its first answer sets (`POESESSID`, a cookie jar), as the app does (`crates/poe2-oracle/src/session.rs`). Measure limits from the office Mac mini, not from hive.

## hive

- hive is shared with other projects. Check `free -g` before a heavy build; use a VM only under the lock.
- `.tmp/` is scratch. If something must live longer than 30 days without being written to, add it to `.tmp/KEEP`. `lanes/tidy.py` deletes the rest; a `target/` over 20 GB it deletes entirely.
- Wait for events (reports, data, deploys) through `session-watch` (skill session-watch), not with loops inside the session.
