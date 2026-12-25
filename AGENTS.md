# PoE2 Oracle — правила для агента

Общие правила агента — `~/.omp/agent/AGENTS.md`, дорожка — навык `lanes`: проектное только через `lane exec -- …`. Как устроены код, проверки, игровые данные, сервис и выпуск — в [CONTRIBUTING.md](CONTRIBUTING.md) ([по-русски](CONTRIBUTING.ru.md)). Здесь — только то, что агенту нужно сверх него. Журнал событий ведётся в [docs/journal.md](docs/journal.md). Программу всегда называть полностью: «PoE2 Oracle» (просто Oracle — ещё и класс Друида в игре).

## Project parameters

| | |
| --- | --- |
| repo | `mttzzz/poe2-oracle`, **публичный**: в git не класть личного — адресов, учёток, переписки, данных игроков и владельца |
| reports | отчёты игроков — issues закрытого `mttzzz/poe2-oracle-reports` (метка `from-app`), файлы отчёта — в его `reports/<n>/` |
| service | oracle.pushka.biz — это `crates/oracle-web`; push в main выкатывает его (workflow «Deploy oracle.pushka.biz», с фильтром путей) |
| sentry | проекта нет |
| checks | **без них не пушить**, git-хука нет. JavaScript (`site/`, `docs/guide/theme/guide.js`, `packaging/render-ui.mjs`): `lane exec -- bun run check` — это `fmt:check`, `lint` и `typecheck`; править — `bun run fmt` и `bun run lint:fix`. Rust, как в CI (`.github/workflows/ci.yml`), в дорожке: `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --exclude poe2-oracle -- -D warnings`; `cargo clippy -p poe2-oracle --all-targets --target x86_64-pc-windows-gnu -- -D warnings` и то же с `--features stand-in`; `cargo test --workspace --exclude poe2-oracle`; `cargo test -p poe2-oracle --lib`. Код только для Windows (например, `price_check.rs`): `cargo check -p poe2-oracle --tests --target x86_64-pc-windows-gnu` |
| runner | `lanes/runner.Dockerfile`: Rust с mingw для windows-gnu, сборка через sccache, и Bun для JavaScript сайта. `node` и шрифта Segoe UI в нём нет, поэтому картинки рисуются на хосте. `lane exec -- bash -lc` теряет cargo из PATH: нужен `bash -c` |
| place | an agent's copy lives where there is room, sometimes on the second machine (skill `lanes`, «Где живёт копия»). From any copy, only as `lane exec --on hive -- …`: `release-sign` and `lanes/publish-release.py` (the key's seed comes on stdin), whatever reads or writes data in `.tmp` (release drafts, data packs and tables, captures of the remnant's book), the guide's build, a build whose file is needed here (an exe for the VM), and the icons of `packaging/icon/`. The dev server (`lane dev up`) is always on hive anyway. The commands of the checks row need no mark; the heavy ones go from the main checkout as `lane exec --on us -- …`. Documentation doesn't travel to the second machine, but `CHANGELOG*.md` (compiled into the app) and `docs/guide/theme/` (checked by `bun run check`) have to |
| stats | панель http://oracle.internal (только LAN); код — `stats/` закрытого `poe2-oracle-launch`; юниты `poe2-stats-serve` и `poe2-stats-collect` |
| tidy | `systemd/poe2-oracle-tidy.*` → `lanes/tidy.py`, каждый день в 02:40 UTC |

## Владелец

- Сообщения ему по проекту — `tg notify -m` из сессии этого проекта (тема сессии в Telegram), не в ленту TUI. Ответ из Telegram придёт в сессию. Спрашивать его — только о действительно сложном: формой `ask` и коротким сообщением в той же теме, что вопрос ждёт (в TUI он заходит редко).
- Push в main — только с его разрешения. Есть постоянное разрешение от 11.12.2026: исправления по отзывам игроков и пакеты игровых данных выпускать без вопроса, полным порядком выпуска (ниже), и сообщать ему итог.
- Людям от его имени (Telegram, Steam, GitHub, почта) — только согласованный с ним текст. В Telegram он отвечает сам. Продвижение и рассылки закрыты: кампания запуска — 23.11.2026, письма стримерам — 11.12.2026. Без его прямого слова не возобновлять и никому не писать. Холодных сообщений с его личных аккаунтов не бывает.
- Сборки и проверки на его ПК — только пока он не играет. После проверки вернуть установленную программу и убрать сборку. Черновик релиза руками ему не ставить: его программа обновляется сама.
- Двоичное содержимое в ленту не выводить (base64 из `fs_read` превращается в стену текста).

## Решения владельца (без его слова не пересматривать)

- Модель цены и сборщик рынка — тупик, удалены 31.10.2026. Цена ищется фильтрами статов с галочками.
- Подписи кода нет и пока не будет: SignPath дважды отказал, другие центры недоступны. Тему не поднимать, Microsoft Store не предлагать.
- WinGet: PR новой версии в `microsoft/winget-pkgs` — только по его просьбе (шаблоны в `packaging/winget/`).
- Пустых версий без изменений не выпускать.

## Отчёты игроков

- Чинить сам баг игрока, а не только конвейер отчётов. Регрессионный тест строится из текста отчёта и падает на старом коде.
- Порядок: исправление → выпуск → только потом закрыть issue комментарием по-русски «Исправлено в X.Y.Z» со ссылкой на релиз.
- `gh` читает `reports/<n>/` закрытого репозитория. В `diagnostics-N.zip` лежат `summary.txt` (последняя ошибка разбора) и `unparsed/` (отвергнутые тексты предметов).

## Выпуск приложения (дополнение к разделу Releases в CONTRIBUTING)

1. Проверки как в CI. Версия в `Cargo.toml` вместе с `Cargo.lock`, разделы в `CHANGELOG.md` и `CHANGELOG.ru.md`, руководство на обоих языках.
2. Рисунки — по разделу Pictures of the app: `app_version` в `site/ui/data/settings{,.regexes}.{en,ru}.json`, перерисовка на хосте hive командой `CHROME=$HOME/.cache/ms-playwright/chromium-<N>/chrome-linux64/chrome node packaging/render-ui.mjs --no-sandbox`. Если в картинке после перерисовки только шум (обычно `og.jpg`, `market`, `xp-overlay`), вернуть её из git.
3. Push main, затем тег `v<версия>`. Черновик собирается около 20 минут.
4. Check the draft: `sha256sum -c SHA256SUMS`; `lane exec --on hive -- cargo run -p release-sign -- verify SHA256SUMS SHA256SUMS.sig <key>`, where the key is the contents of `crates/auto-update/release-signing-key.pub`, not its path; FileVersion and ProductVersion inside the installer.
5. Смоук на чистой Win11-ВМ hive: поставить прошлую версию, обновить её тем же путём, что делает программа, проверить лог (ни WARN сверх ожидаемых, ни ERROR, ни panic), удалить. ВМ принадлежат стенду pushka-vpn (`~/projects/pushka-vpn/scripts/vm-win.sh`); перед работой взять `flock` на `/tmp/pushka-vm-<ВМ>.lock`. Команды, где vm-win.sh сам зовёт sudo (`reset-clean`, `stop`), из omp запускать как `sudo -n -u mttzzz env HOME=… XDG_RUNTIME_DIR=… DBUS_SESSION_BUS_ADDRESS=… PATH=… vm-win.sh <ВМ> <команда>`, иначе мешает `no_new_privs`. Сценарий и скрипты прошлого смоука — в `.tmp/vm-smoke-<версия>/`.
6. `gh release edit v<версия> --draft=false --latest`. Через секунды релиз отдаёт oracle.pushka.biz, программа владельца обновляется сама: в `%LOCALAPPDATA%\poe2-oracle\data\logs\poe2-oracle.log` появляется «updated to version X».

## Пакеты игровых данных (дополнение к разделу Game data packs)

- Номер `YYYYMMDDNN` ставится по дате коммита в UTC. Новая версия данных меняет подпись «game data …» на рисунке настроек (`site/ui/data/settings.{en,ru}.json`): нужно перерисовать `settings.webp`.
- Check the draft: `sha256sum -c`, the signature, and the archive must match `lane exec --on hive -- cargo run -p oracle-data --release --locked -- build <folder> --version <N>` byte for byte. Publish with `--latest=false`. For about two minutes, until the service picks the pack up, `/api/v1/data/latest` answers 503; then the owner's app logs "updated to game data N".
- Exiled Exchange 2 не ждать: названия на обоих языках, новые основы, камни и строки модов берутся из таблиц игры и списков сайта торговли (генераторы делают это сами). От EE2 нужны только картинки и необычные формы строк.
- The generators are in `packaging/data/` (section Regenerating the data tables). Their inputs are in `.tmp`, so run them as `lane exec --on hive -- …`. After a change to a generator, the old inputs must give the old table byte for byte.
- Хотфикс игры — ещё не повод выпускать пакет: сначала сверить содержимое. У RePoE — blob sha файлов `data/mods.json` и `data/base_items.json` в `repoe-fork/poe2` (ветка master); таблицы игры — выгрузкой с CDN (навык `poe2-dat-table-export`).
- Классы предметов: `crates/item-parser/tests/fixtures/itemclasses.tsv` и `categories::ITEM_CLASSES` перепинивать на полный дамп каждого большого патча. Имена, которые печатали прежние клиенты, — в `categories::EARLIER_CLASSES`.
- Арт уникальных, которых ещё нет в базе Exiled Exchange 2, — в `packaging/data/unique-art.tsv`, и только если файл в ссылке совпадает с артом этой уникальной в файлах игры (UniqueStashLayout → ItemVisualIdentity). Ссылку на арт без GGG не собрать: сервер проверяет хеш в ней.

## Сеть

- hive и ПК владельца выходят в интернет с одного адреса, поэтому лимиты сайта торговли у них общие с его программой. С hive к trade API — только единичные запросы; списки и арт брать у poe2scout или из файлов игры. Исключение одно: ночной сборщик цен камней для плашек реликтов — `stats/gem_prices.py` закрытого `poe2-oracle-launch`, юнит `poe2-gem-prices`. Он шлёт запрос раз в 30 секунд и останавливается, если владелец играет.
- У fetch на сайте торговли есть скрытый лимит: меньше 20 запросов за 10 минут с одного адреса. 429 без заголовков `x-rate-limit` — это скрытое правило; про «бан по IP» не писать.

## hive

- hive общий с другими проектами. Перед тяжёлой сборкой — `free -g`; ВМ занимать только под замком.
- `.tmp/` — черновики. Что должно жить дольше 30 дней без записи, — внести в `.tmp/KEEP`. Остальное `lanes/tidy.py` удаляет; `target/` больше 20 ГБ он удаляет целиком.
- Ожидание событий (отчёты, данные, выкатка) — через `session-watch` (навык session-watch), не циклами внутри сессии.
