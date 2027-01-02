# Privacy

PoE2 Oracle has no account of its own and no profile of you. Unless you turn it off, it sends its own
service anonymous statistics, in numbers only: how long the app was open while the game ran, how many
price checks you made and which features you use, under a random id of the installation that names
no person and no computer (see [What the service counts](#what-the-service-counts)). The app talks
only to the services below: for prices and pictures, for updates, for those statistics and, only
when you send one yourself, for a report to the developer. Signing in to pathofexile.com is
optional; signed in, the app searches the trade site, and presses its buttons on listings when you
do, with your session (see [Signing in to pathofexile.com](#signing-in-to-pathofexilecom)).

## What is sent where

| Service | When | What is sent |
|---|---|---|
| Path of Exile trade site: `www.pathofexile.com` and `ru.pathofexile.com` | The list of leagues and both sites' catalogs (modifiers, exchange items, item bases): at start and while running, when the saved copy is older than an hour (leagues) or six hours (catalogs). On a price check, unless the Currency Exchange prices the item: the search, then the found listings; the same search again within two minutes reuses them. An exchange item is searched only when neither GGG's record nor poe2scout prices it, or when you ask for its listings. Signed in, also the site's account page, to check the session: at start, when you sign in and when the trade site refuses a **sum** row; and, on `www.pathofexile.com`, your Private Leagues page and the page of each of your PoE 2 private leagues: once the site accepts the session (or doesn't answer its check), each time you open the settings, when you click **Refresh** in **Account**, and by themselves every hour by default (**Refresh automatically**: 15 minutes, 1 hour, 6 hours or off). Signed in, also each time you press **To hideout** or **Whisper** on a listing: one request per press. | For catalogs and pages, nothing but the request. For a check, the search itself: league, item class or base, the selected filter rows with their bounds, the sellers and price choices. For a press of **To hideout** or **Whisper**, the token the site gave with that listing, and after **In demand** that you go anyway. Items from a Russian client are searched on `ru.pathofexile.com`, from an English one on `www.pathofexile.com`. |
| `api.poe2scout.com` | At start, when you change the league, and after a check, when the saved prices are older than 30 minutes. | The league, to get the prices of unique items, the Currency Exchange's last seven days and item pages, and the prices of exchange items not traded lately. |
| `web.poecdn.com` (the game's server for pictures and exchange data) | When the panel shows an item picture or a currency icon, and when a check meets an unidentified unique whose base has several: the pictures of those uniques not downloaded before. At start, when you change the league, and during checks at most every 10 minutes: each complete hour of GGG's record of the Currency Exchange's trades not downloaded yet. And when you check an exchange item whose last seven days poe2scout doesn't have: one hour of that record from each of those days. | Requests for those pictures, and for the hours of exchange data, which are the same for every league and player: nothing about you or your league. |
| `oracle.pushka.biz`, PoE2 Oracle's own service | Updates, while **Update automatically** is on (the default): a connection opened about 10 seconds after start and kept open for as long as the app runs, opened again when it drops; downloads when a newer version or newer game data is out. Gem prices, while **Runeshape combination prices** is on (the default): only while an open [remnant's book](remnants.md) shows a skill gem, and not again for six hours after an answer. Statistics, while **Send anonymous statistics** is on (the default): a day's numbers about 30 seconds after the app starts, then every 15 minutes while they change, when the Moscow day turns and when the app exits; and once more when you uninstall the app. Reports: only when you click **Send** in the [report window](report.md). The site: when you open its pages in a browser. | Updates: the connection's request, which carries no cookie, account or id, only the app's User-Agent with its version. The first connection after each start also carries a few flags in its address, which the service counts (see [Counts from requests](#counts-from-requests)): `start=1` and, as they apply, `first=1` (this installation's first start), `from=<version>` (the version that ran last time, if it was another one), `lang=en` or `lang=ru` (the interface language) and `dev=1` (a build the developer made for testing); with statistics off it carries `start=1` and `nostats=1` only; the reconnections after it carry none. Over the connection the service sends the latest app and game data versions, and a keep-alive line every 25 seconds. When something newer is out: a request for the latest release or game data pack, then the installer or the pack, its `SHA256SUMS` and that file's signature, which the service passes on from the project's private GitHub repository. Gem prices: a request with no cookie, account or id, only the app's User-Agent with its version, and nothing about you, your league or your book; the answer lists the prices of the gems in every league it has them for, and the service counts nothing about it. Statistics: the installation's random id and the numbers of a day, field by field as [Anonymous statistics from the app](#anonymous-statistics-from-the-app) lists them; at uninstall, the id, the day the installation began and the version (see [The uninstall message](#the-uninstall-message)). Reports: see [Reports](#reports). The site: your browser's request for a page, as for any site, with the site's cookie (see [The site](#the-site)); the link to the installer carries `?from=<tag>` when you came by a link tagged with where it was published. |

Signed out, no request for prices, pictures or updates carries your account. The trade site gives
every visitor a cookie, `POESESSID`, to tell one visitor's requests from another's; PoE2 Oracle sends
it back, as a browser does, to the trade site only, and keeps it only until the app closes: nothing in
it says who you are. The statistics carry the installation's random id (see
[Anonymous statistics from the app](#anonymous-statistics-from-the-app)) and nothing else that could
name you; a report carries what [Reports](#reports) lists, and only when you send it. Signed in, the
requests to the trade site carry your pathofexile.com session instead, in the cookie of the same
name; no other request does. Each request carries the same fixed User-Agent string for every player,
`PoE2-Oracle/<version> (+https://oracle.pushka.biz)`: it names the app, as GGG asks of tools that
call its sites, and says nothing about you. As with any request on the internet, each service sees
your IP address.

While **Update automatically** is on, the connection to oracle.pushka.biz stays open, so the
service sees your IP address, and from the User-Agent the app's version, for as long as the app
runs; the first connection after each start adds the flags described in
[Counts from requests](#counts-from-requests). Turn it off in the settings, section **General**,
group **Updates**, or untick it on the installer's first page before the first start, and PoE2
Oracle doesn't connect to oracle.pushka.biz for updates. The statistics have a switch of their own,
**Send anonymous statistics**, in the same group: with updates off the app still sends them while it
is on, and with it off the app still takes updates while they are on. With both off, PoE2 Oracle
connects to oracle.pushka.biz only for a report you send and for the gem prices above; turning
**Runeshape combination prices** off, in the settings, section **Price check**, stops the latter.

The links on the panel (**poe2db ↗**, **wiki ↗**, **Craft of Exile ↗**, **poe2scout ↗**,
**…/trade ↗**) open in your browser when you click them: poe2db.tw, www.poe2wiki.net,
beta.craftofexile.com, poe2scout.com and the trade site. The Craft of Exile link carries the item
in its address: its base, item level, rarity and modifiers. PoE2 Oracle itself never contacts
poe2db, the wiki or Craft of Exile.

## Reports

Nothing goes to the developer until you click **Send** in the [report window](report.md) or on the
site's [report form](../../report.html).

A report from the app carries your text, the contact if you gave one, the app's version, the
interface and client languages, your Windows version, the league and the interface scale, and what
you attached: the item's name and text (**Item**), what PoE2 Oracle reported when it closed
(**Crash**), and the [diagnostics report](troubleshooting.md#collecting-a-diagnostics-report) while
**Attach diagnostics** is on. A report from the site's form carries only your text and the
contact.

oracle.pushka.biz passes each report on to the developer and keeps none of it itself:

- as an issue in a private GitHub repository, kept apart from the app's source code, with
  everything above: the diagnostics report and the item's or the crash's text are files in that
  repository, linked from the issue;
- as one Telegram message telling the developer a report came in, with a link to the issue. Only
  when GitHub can't take the files do they go to Telegram instead, attached to that message.

Only the developer reads them. You need no account, on GitHub or anywhere else.

Apart from the counts in [What the service counts](#what-the-service-counts), your IP address is
used only for limits: how many reports, statistics and uninstall messages come from one address,
how many new visitor rows it makes in a day, and how many update connections it holds at once (8).
It is not logged. A count of those is forgotten when its time window ends, at the latest at the end
of the day, Moscow time; a connection's, when the connection closes. The service's logs note each
report's kind, whether it came from the app or the site, the app's version, its issue number and
the size of its diagnostics report, never its text or the contact.

## What the service counts

oracle.pushka.biz counts, per day (Moscow time), what the app and the site's visitors do. Three
kinds of numbers come in: the anonymous statistics the app sends, which you can turn off
([Anonymous statistics from the app](#anonymous-statistics-from-the-app),
[Turning statistics off](#turning-statistics-off) and [The uninstall message](#the-uninstall-message));
the visits to the site ([The site](#the-site)); and the counts the service makes from the requests
it answers ([Counts from requests](#counts-from-requests)). Only numbers and the random ids
described below are kept, never a name, an account or a contact, and
[How long it is kept](#how-long-it-is-kept) says for how long.

### Anonymous statistics from the app

While **Send anonymous statistics** is on, the app tells the service how it is used. It is on by
default; [Turning statistics off](#turning-statistics-off) says where to switch it off and which
installations start with it off. In these statistics a *player* is an installation that was open
while the game was running.

**The install id.** The first time the app runs with statistics on, it makes a random id for the
installation, a version 4 UUID (for example `3f2b8c1e-5d4a-4b7e-9c10-2a6f8e0d1b34`), and keeps it,
with the day the installation began, in `install.json` in `%LOCALAPPDATA%\poe2-oracle\data`. Chance
alone makes it: it isn't derived from your computer, your Windows account, your name or anything
you did. It names no person, account or computer: a new id is a new installation, and deleting the
file makes the app create a new one. Uninstalling leaves the file, so a reinstall goes on under the
same id; ticking **Settings and cache** in the uninstaller removes it with the rest. The id has one
purpose: telling that the days of one installation belong together, which is how the service counts
how many installations play, for how long, and how many come back.

**The day's statistics.** For each day (Moscow time) the app was used, it sends one set of numbers
to oracle.pushka.biz as JSON over HTTPS: about 30 seconds after the app starts or after you turn
statistics on, then every 15 minutes while the numbers keep changing, within a minute after the
Moscow day turns, and when the app exits (a try of two seconds at most, which never holds up the
app). Only a day whose numbers changed since the service took them is sent. Until it has taken
them, the numbers of today and the seven days before wait in `usage.json`, beside `install.json`;
when the service can't be reached they go again after waits of one, two, four, eight and then
fifteen minutes, and a day more than a week old is dropped. A set tells a day's totals so far, so a
day may be sent more than once while it grows; the service keeps, of each number, the largest it
was told, so nothing is counted twice. A set holds exactly these fields, and nothing else:

| Field | What it is |
|---|---|
| `install` | The installation's random id |
| `installed` | The day the installation began: its first start or, for an installation older than the id, the day its data folder was made |
| `day` | The day the numbers are of |
| `version` | The app's version, such as `0.2.8` |
| `lang` | The interface language: `en` or `ru` |
| `game_minutes` | The minutes of that day in which the app was open and a window titled “Path of Exile 2” existed, in front or not: the app looks once a minute, and a day holds 1,440 at most |
| `counts` | How many times of each kind the app counted that day: the list below |

The counts, each a whole number for the day:

| Count | What it counts |
|---|---|
| `start` | Starts of the app; a second launch that only opens the running copy's settings isn't one |
| `start_autostart` | Of those starts, the ones Windows made when you signed in (**Start with Windows**) |
| `price_check` | Price checks: your hotkey pressed while the game copied an item's text, counted even when the app then can't read or price the item |
| `trade_button` | Presses of the trade site's own buttons on a listing (**To hideout**, **Whisper**), also when the press is stopped before anything is sent (signed out, expired token, rate limit) |
| `copy_whisper` | Clicks on ✉ that copy the whisper to a seller |
| `quick_action_chat` | **Chat** quick actions that the app really typed into the game: not while the game isn't in front, not a command it refuses, not a held key's repeat |
| `quick_action_stash_search` | **Stash** quick actions that the app really typed into the game, on the same terms |
| `quick_action_regex` | Saved regular expressions that their own key really typed into the game's stash search |
| `xp_overlay_minutes` | Minutes in which the game's window existed and the XP overlay's level plate was on the screen |
| `link_poe2db`, `link_wiki`, `link_craft_of_exile`, `link_poe2scout`, `link_trade` | Clicks on the price panel's links **poe2db ↗**, **wiki ↗**, **Craft of Exile ↗**, **poe2scout ↗** and **…/trade ↗**, each counted by itself |
| `tour_finished` | The first-run tour gone through to its last stop; skipping it doesn't count |

Nothing else goes in. No item or its text, no price, league, character or account name, no hotkey
or text you typed, nothing from the clipboard or the screen, no file path, Windows user name or
detail of your computer. The service also sees the address a set comes from, as any server does; it
uses it only to limit how many sets one address may send, and doesn't keep it with the numbers.

### Turning statistics off

**Send anonymous statistics** is in the settings, section **General**, group **Updates**, right
under **Update automatically**; the installer's privacy page has the same box. It is on by default,
with one exception: an installation that had **Update automatically** off when it got this version
starts with statistics off, so that updating never makes someone who stayed away from the service
send anything, and the installer's box starts unticked for it too. Whichever way you switch it
afterwards stays.

With statistics off:

- nothing is counted, and the app sends no numbers: those not yet sent are deleted, not kept for
  later;
- the uninstaller sends no uninstall message;
- the first connection after each start, the one the updater opens while **Update automatically**
  is on, carries `start=1` and `nostats=1` in its address and nothing else: no first-start flag, no
  earlier version, no interface language. The service counts that a start happened, and nothing more
  about it;
- the installation's random id, if it has one, stays in `install.json` and isn't sent; turning
  statistics on again goes on under the same id, with the counting starting again from zero, and
  deleting the file makes the next id new.

### The uninstall message

While statistics are on, the uninstaller sends the service one small message: the installation's
id, the day it began and the version that was installed. It does so by starting the app once, with
nothing shown, after closing it and before removing any file, also in a silent uninstall such as
WinGet's; it waits for it a few seconds at most, so that no uninstall hangs on it. An installation
that never ran with statistics on has no id and says nothing. The message lets the service tell that
an installation has ended, and how long it lasted. Nothing else goes with it, and with statistics
off nothing is sent.

### The site

When you load a page of the site (the landing pages, the guide and the forms; pictures, styles and
scripts aren't pages), your browser gets one cookie of the site's own, `oracle_visitor`, unless it
has it already. It holds a random id, 32 hexadecimal digits, that names nobody. It goes back to
oracle.pushka.biz only, with `HttpOnly` (the page's scripts can't read it), `SameSite=Lax` and, over
https, `Secure`, and it is kept for 396 days, about 13 months. It exists to tell a visitor who comes
back from a new one; a visitor who clears their cookies is a new one. The site's other cookie,
`lang`, holds only `en` or `ru`: your own click on a language link sets it, for a year, so that the
site opens in your language.

For each visitor id and each day, the service keeps one row, of exactly this:

- how many pages were loaded;
- where the visit came from, as of the day's first page: the tag of the link, when it was published
  with `?from=` and is one of a fixed list (`reddit`, `forum`, `discord`, `youtube`, `steam`,
  `wiki`, `lists`, `creators`, `article`); else the group of the site that sent you, from a closed
  list (`search` for Google, Bing, Yandex, DuckDuckGo, Ecosia and Yahoo, `reddit`, `github`,
  `youtube`, `discord`, `poe_forum` for the pathofexile.com forum, `steam`, `twitch`, `x`,
  `telegram`, `vk`, or `other` for any other site); else `direct`, when there is no referring page
  or it is this site's own. Only the host of the referring page is read, and only to pick the
  group: the rest of its address goes nowhere;
- the language of the page loaded last that day, `en` or `ru`, told by the page's address (`/ru/`
  or not), never by your browser's language;
- whether the installer was downloaded through the site;
- whether any request of the day came without the cookie, which is how a first visit shows.

No address and no User-Agent is kept in a row, or anywhere next to it. Requests that are no person at
a browser (crawlers, link previews, command-line tools, headless browsers, monitors and scanners,
which the service tells by their User-Agent) get no cookie and no row, and count only as a bot's page
views and downloads. The developer's own address is left out of every count.

The service also still counts from the requests themselves: how many pages were loaded and how many
different visitors loaded one in a day, made as described in
[Counts from requests](#counts-from-requests), with the browser's User-Agent; for a visit that
arrived by a tagged link, the same two numbers and how many times the installer was downloaded
after such a visit. To tell that, the page's script keeps the tag in your browser tab's session
storage, which the browser drops when the tab closes, and adds it to the download button's link; a
tag that isn't on the list counts nothing. The landing pages ask the service for the latest
version's number, which they show under their download buttons; that request counts nothing.

### Counts from requests

The service also counts from the requests it answers, with no id in them. These counts cover every
version of the app, including one that sends no statistics and one whose statistics are off: they
are made from the connection itself. Your IP address is used for them only in the hash described
below.

- **The app's connections and update checks**, in total and by the version in its User-Agent, only
  while **Update automatically** is on (with it off the app opens no update connection). Only the
  versions of the newest published releases, sixteen at most, get a count of their own; any other
  text there counts as `other`.
- **How many different installations were active** in a day and in a week (Monday to Sunday), in
  total and by version. The service can't tell installations apart by these counts and doesn't try
  to; it tells *connections* apart. For each one it makes a hash (SHA-256) of the connection's
  address and the User-Agent's product name (`PoE2-Oracle`, without the version, so that an update
  doesn't make one installation two), mixed with a random salt. The salt is made anew for each day
  and for each week, is kept in the service's database only until that period is over (plus a
  couple of hours) and is never written to a log, so one address can't be followed from one day to
  the next. The hash goes into a HyperLogLog sketch: a table of small numbers of a fixed size, which
  holds no hashes and no addresses and from which only the approximate number of different ones can
  be read. Players who share an address, such as a shared line or a mobile network, count as one, so
  the number is a floor. An installation that stays connected for days counts for each day it is
  connected.
- **Starts**, from the app's first connection after it starts, and never from the reconnections
  after it: the app adds a few flags to that one request. That it is a start; that it is this
  installation's first start; the version it ran the last time, if that was another one; and the
  interface language, `en` or `ru`; with statistics off, only that it is a start and that statistics
  are off. The service turns them into counts: starts, new installations, updates from one version
  to another (`0.1.2` → `0.1.3`, both among those releases, else `other`) and starts by language.
  For this the app keeps small marker files in `%LOCALAPPDATA%\poe2-oracle\data`:
  `last-run-version`, the version of its last start the service was told about, and, in builds the
  developer makes for testing, an empty file `dev`: the service counts such a start as a developer's
  start and as nothing else.
- **Installer downloads**, by who fetched them: the site's button (or any link to the file) or the
  app's updater, told apart by the User-Agent; the updater's also by the version it fetches.
  Downloads of game data packs and of the other release files (`SHA256SUMS` and its signature), and
  reports by kind, are counted as before.

### How long it is kept

- **On the service**, every counter and every row, the app's days and uninstall messages and the
  site's rows alike, is kept for 120 days after its day and then deleted.
- **In the developer's archive.** Every 30 minutes a computer of the developer's own, at his home,
  copies the service's rows, with their ids, and its counters into one file, in a folder that only
  his user account can open: no cloud and no third party. The archive keeps the rows for 13
  months and then deletes them a week at a time. What it keeps indefinitely are totals with no id in
  them: the service's counters per day and per week, and a summary of each week made from the rows
  before they go: how many installations played and for how long, how many stayed, came back or
  left, which features were used, how many uninstalled, how many visitors came to the site, from
  where, and in which language. The archive holds no IP address, no User-Agent, no name, e-mail,
  item, price or text.

## Signing in to pathofexile.com

Signing in is needed only for private leagues, the **sum** rows among the filters (see
[Account](settings.md#account)) and the trade site's buttons on listings (see
[The trade site's buttons](price-check.md#the-trade-sites-buttons)), and the site takes more searches
from a signed-in account (see [Request limits](price-check.md#request-limits)). **Sign in** opens
pathofexile.com's own sign-in page in a window of the app, a Microsoft Edge WebView2 browser, where
you sign in as on the site: with your password, or through Steam, PlayStation or Xbox. PoE2 Oracle
never sees your password. It takes only the session the site gives that browser, the cookie
`POESESSID`, and checks it on the site's account page.

- **What is kept.** The session alone, in Windows' Credential Manager, as the generic credential
  `PoE2 Oracle/pathofexile.com` (user name `POESESSID`). Windows keeps it encrypted for your Windows
  user on this computer, and it never goes to another one. It is not in the settings file, the logs
  or the diagnostics report.
- **Where it goes.** In the `Cookie` of the requests to `https://www.pathofexile.com` and
  `https://ru.pathofexile.com` (searches, listings, the buttons on listings, leagues, catalogs, the
  account page, your private leagues' pages). Never to poe2scout, the game's picture and exchange
  server or oracle.pushka.biz, and never in a report.
- **The sign-in window.** It opens https pages only, and its title names the site of the page it
  shows: signing in through Steam, PlayStation or Xbox goes through their pages. Its browser runs
  in private mode, in a folder of its own, `%LOCALAPPDATA%\poe2-oracle\data\login-browser`, which
  is deleted once the window has closed, or at the next sign-in or start if something interrupted
  that.
- **Removing it.** **Sign out** in the settings, section **Account**, deletes the session from
  Credential Manager, and PoE2 Oracle no longer sends it. Uninstalling deletes it too, whatever you
  tick. You can also delete it yourself: **Control Panel → Credential Manager → Windows
  Credentials**, entry `PoE2 Oracle/pathofexile.com`.

## What it reads on your computer

- **The clipboard**, only during a price check or a quick action. A check reads the item text the
  game copied and then puts back what you had copied before. A quick action puts its text on the
  clipboard for a moment, marked to stay out of Windows' clipboard history, and then restores
  yours. What was copied as private, such as a password from a password manager, is not put back:
  the clipboard is left empty instead, and you copy the password again when you need it.
- **The keyboard**, through a keyboard hook that is on only while the price panel is open and, if
  a [quick action](quick-actions.md) has a key, while the game is in front. Meanwhile the app notes
  when each key goes down and up, so that holding a quick action's key sends it once, and while
  the panel is open it takes <kbd>Esc</kbd>, which closes the panel and doesn't reach the game.
  Nothing of it is saved or sent. The rest of the time the hook is off, and the app learns only of
  its own hotkeys and, for the XP overlay and the remnant prices, that a key was pressed (see
  **The screen** below).
- **The mouse button and the pointer**, only while the price panel is open and **Close on a click
  outside** (section **Price check** of the settings, off by default) is on. Up to a hundred times
  a second the app asks Windows whether the main mouse button is down and, at a press, where the
  pointer is, to close the panel when the click falls on the game outside it. It is not a hook: the
  click is not intercepted and reaches the game as usual. Nothing of it is saved or sent.
- **The game's settings file**, `Documents\My Games\Path of Exile 2\poe2_production_Config.ini`:
  the display mode, the client language (which the **Auto** interface language follows) and the key
  for advanced item descriptions. Read only.
- **The Windows display language**, only to pick the interface language on **Auto** before the game
  has ever run.
- **The game's log**, `Client.txt` in the game's `logs` folder: level-ups, area changes and returns
  to character selection for the [XP overlay](xp-overlay.md). Read only. The first time, it also
  reads back up to 64 MB of the log's end, for each character's latest level-up, to record
  [your characters' levels](#what-it-keeps-on-your-computer) for the overlay. And for the
  [remnant prices](remnants.md), when an open book has a row for a Thaumaturgic Flux: the level of
  the area you're in, which says what flux the row gives.
- **The screen**, for the XP overlay: the strip of pixels where the experience bar is, and a few
  rows along the top of the flask and skill panels' rails, where the plates stand. While the game
  is in front, and for two seconds after you switch away, the rails are looked at twenty times a
  second while you move the mouse or press keys, so that a plate steps aside the moment a tooltip
  covers its rail, and less and less often once you leave them alone, down to every two seconds;
  the bar at most twice a second. For that it notes when you use the mouse or the keyboard, never
  which key or where. While the game is behind another window, the rails are looked at every two
  seconds and the bar every ten, or two seconds after a look that finds it changed or can't read
  it; while it is minimised, not at all. Nothing of it is sent and no pixel is saved; only where the
  bar stood is kept, for each of your characters (see
  [What it keeps on your computer](#what-it-keeps-on-your-computer)). And for a price check of an
  unidentified unique whose base has several uniques, a square of the screen around the pointer,
  nine inventory cells across: read once as you press the hotkey, compared in memory with those
  uniques' pictures to tell which one it is, and dropped; it is never saved or sent. And for the
  [remnant prices](remnants.md), while the game is in front: one small patch of the screen where the
  book's ornament is (about 200×60 pixels on a 4K screen), several times a second while you move the
  mouse or press keys and less often otherwise, and only while the book is open, its column of
  runes. The pixels are compared in memory, never saved and never sent. Nothing is typed or clicked
  in the game, and the game's memory and files are not touched.

## What it types into the game

Only when you press one of its hotkeys: the game's item-copy shortcut for a price check, or the text
of a [quick action](quick-actions.md).

## What it keeps on your computer

| What | Where |
|---|---|
| Settings, with waystone marks and quick actions | `%APPDATA%\poe2-oracle\config\settings.json` |
| Logs of the current and the previous run | `%LOCALAPPDATA%\poe2-oracle\data\logs` |
| Item texts the app could not fully read, the last 100 | `%LOCALAPPDATA%\poe2-oracle\data\unparsed` |
| Trade site catalogs, exchange and poe2scout prices, skill gems' prices, unique items' pictures, downloaded updates | `%LOCALAPPDATA%\poe2-oracle\cache` |
| After a crash, what PoE2 Oracle reported, until you send that report or close its window | `%LOCALAPPDATA%\poe2-oracle\data\crash\last-crash.txt` |
| After an update, which one it was (from which version to which) and, if its restart closed the settings window, the section that window showed, until the next start has said so and opened the window again | `%LOCALAPPDATA%\poe2-oracle\data\last-update.json` |
| The version of the last start the service was told about, for the next start to say whether it is a first start or an update, and from which version | `%LOCALAPPDATA%\poe2-oracle\data\last-run-version` |
| In a build the developer makes for testing, an empty marker: the service counts such a start as a developer's and as nothing else, and such a build keeps and sends no statistics | `%LOCALAPPDATA%\poe2-oracle\data\dev` |
| The installation's random id and the day it began, once the app has run with statistics on; kept while statistics are off | `%LOCALAPPDATA%\poe2-oracle\data\install.json` |
| While statistics are on: the numbers of the last week's days and which of them the service has taken; deleted when statistics are turned off | `%LOCALAPPDATA%\poe2-oracle\data\usage.json` |
| The installed game data pack, and the last damaged one set aside | `%LOCALAPPDATA%\poe2-oracle\data\game-data` |
| For the XP overlay: the names of your 20 most recent characters, their levels and where their experience bars stood; it never leaves your computer | `%LOCALAPPDATA%\poe2-oracle\data\xp-levels.json` |
| Your pathofexile.com session, while you are signed in | Windows' Credential Manager: `PoE2 Oracle/pathofexile.com` |
| The sign-in window's browser, while the window is open | `%LOCALAPPDATA%\poe2-oracle\data\login-browser` |
| The start-with-Windows entry, when turned on | Registry: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value `PoE2 Oracle` |

The logs note what the app did, such as the name and base of each checked item and how many
listings were found; they do not keep the full item text.

The [diagnostics report](troubleshooting.md#collecting-a-diagnostics-report) is written only when
you ask for it: **Collect report** in the settings and **What's inside** in the report window save
it on your desktop, for you to open and to send wherever you decide; a report you send with
**Attach diagnostics** on takes it to the developer (see [Reports](#reports)). In it, and in what a
crash left, the paths of your user folder and of your Desktop, Documents and AppData folders,
wherever Windows keeps them, are replaced by `%USERPROFILE%`, `%DESKTOP%`, `%DOCUMENTS%`,
`%APPDATA%` and `%LOCALAPPDATA%`, and your Windows user name, if it has three characters or more,
by `%USERNAME%` wherever else it stands as a word of its own.

Uninstalling always deletes the saved session and the start-with-Windows entry; with **Settings and
cache** ticked, it removes everything in the table above. Reports saved on your desktop stay until
you delete them. See [Updates and uninstall](updates.md#uninstall).
