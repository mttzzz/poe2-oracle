# Changelog

**English** · [Русский](CHANGELOG.ru.md)

All notable changes to PoE2 Oracle are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
<!-- ANCHOR: releases. The guide's "What's new" page shows every section below, up to ANCHOR_END. -->

## [1.1.13] - 2027-01-02

### Changed

- **A remnant's plate shows how many pieces its price is for.** The price is the whole reward's, and
  "44" beside three Chaos Orbs read as the price of one. A reward of several now has what makes up
  the price under it: 3×14.6.

## [1.1.12] - 2027-01-02

### Fixed

- **Prices show at once beside every row of a remnant's book.** Now and then a row, or the whole
  book, had none until you moved the pointer over it. The game draws a blue frame around the runes
  the remnant already has, and under it PoE2 Oracle couldn't always tell the rune, the palest one
  most of all. It now reads runes without what the frame covers.

## [1.1.11] - 2027-01-02

### Fixed

- **The last seven days show for the new league's currency.** That chart came from poe2scout, which
  has none of Path of Exile 2 1.0's Forgemarks and Bloodmarks, nor some fifty other exchange items,
  new lineage gems and soul cores among them: their card said "not enough data". Their week now
  comes from GGG's own record of the exchange. The first time it shows a moment after the price.

### Changed

- **Exchange prices take less to download.** An hour of GGG's record now travels compressed, a
  quarter of a megabyte instead of more than four, so the first price after a start shows sooner on
  a slow connection.

## [1.1.10] - 2026-12-31

### Fixed

- **No more pauses after every other check.** PoE2 Oracle stopped one search short of each of the
  trade site's limits, so checking items in quick succession paused for a second or two almost every
  time. It now uses each limit in full. It keeps one search in reserve only while your browser or
  another trade tool is searching from the same connection.
- **A shorter wait once a limit is reached.** The site forgets past searches in steps, a quarter of a
  minute's worth at a time. The app now knows those steps and searches again up to 15 seconds sooner,
  or up to a minute sooner at the five-minute limit.

## [1.1.9] - 2026-12-30

### Added

- **Sign in right where the limit holds you.** The trade site lets signed-in players search twice as
  much. When a check waits at such a limit and you aren't signed in, the panel now says so and shows
  **Sign in** under the countdown. Once you are in, the check goes on by itself.

## [1.1.8] - 2026-12-30

### Added

- **Hotkeys with Space.** The price check, quick actions and saved regular expressions can take a
  combination such as `Ctrl+Space`: Space with `Ctrl` or `Alt`. The default stays `Ctrl+E`.

### Fixed

- **Many checks in a row no longer end in a ten-minute wait.** Without signing in, the trade site
  took every request for a new visitor's, and after about a dozen quick checks it refused the next
  one for ten minutes. PoE2 Oracle now sends back the cookie the site gives it, as a browser does, so
  only the site's usual limit is left: 30 checks in five minutes, or 60 signed in.
- **The wait at that limit is as short as it can be.** The app used to wait until all of your recent
  searches were forgotten, up to five minutes. Now it searches again as soon as the site has room for
  one more.

## [1.1.7] - 2026-12-30

### Fixed

- **Price checks work again without signing in.** On December 30 the trade site cut how complex a
  search may be for players who aren't signed in, and refused the usual check of almost any rare or
  unique item. PoE2 Oracle now makes such a search simpler by itself: it keeps the modifiers that say
  most about the price and leaves lesser filters out first. A note over the listings says what was
  left out, and **Sign in** beside it brings the whole search back.
- **The sign-in window opens in front of the price panel.** Opened from the panel, it used to come up
  behind it, half covered. The panel now waits behind the window, and says so when the window can't
  open.

## [1.1.6] - 2026-12-30

### Fixed

- **An item the trade site has renamed is searched by its new name.** The Russian trade site renamed
  Wings of Caelyn before the game did and no longer knows the name the game copies, so a check of the
  helmet ended in an error, and so did the listings of its Legacy rune. PoE2 Oracle now asks the site
  for the name the site lists, whenever the two differ.

## [1.1.5] - 2026-12-29

### Fixed

- **Items with shortened modifier lines are read in full.** Some players shorten the small line over a
  modifier in their English client: `P "Cruel" T3` instead of `Prefix Modifier "Cruel" (Tier: 3)`.
  PoE2 Oracle took no tier, prefix, suffix or fractured mark from such lines, so a check of a rare
  item often selected nothing and found 10,000 listings. It now reads them like the full ones.

## [1.1.4] - 2026-12-29

### Fixed

- **A modifier counted in one of the item's properties is no longer missing from the list.** A
  shield's increased Block chance, a weapon's increased Physical Damage, armour's increased Evasion
  Rating and the like went into the property's value, and their own lines disappeared from the
  prefixes and suffixes. Each is now listed with its tier and says which value it is in, such as
  **counted in Block: 33%**. Click that value to add it to the search or take it out. What a check
  searches for stays the same.

## [1.1.3] - 2026-12-27

### Fixed

- **Lineage support gems are priced from the Currency Exchange again.** Since Path of Exile 2 1.0 the
  trade site's list of what the exchange trades has none of them, so a check of one searched trade
  listings instead. PoE2 Oracle now takes what that list leaves out from the game's own: the market
  card shows the price, and the check spends none of your trade site requests. The same goes for five
  omens, Soul Core of Vizoma and Thaumaturgic Flux of levels 5 to 7.
- **A seller going offline no longer costs you the whole page of listings.** When one left the game
  between the search and the answer with the listings, the panel showed an error instead of them.

## [1.1.2] - 2026-12-25

### Fixed

- **The prices beside a remnant's book stay under the game's tooltip.** With the pointer on a rune the
  game opens a tooltip over the rows around it. The prices of the rows it covered went and the gold
  moved to another row; with the tooltip over the book's title all of them went. A price now stays
  until the tooltip covers its whole row, and the gold stays on the dearest one.
- **A combination newer than PoE2 Oracle's data gets no price instead of a wrong one.** After a game
  patch a row could get the price of a shorter combination that starts with the same runes.

## [1.1.1] - 2026-12-24

### Changed

- **The price panel closes when you leave the game.** It used to stay over the browser or chat you
  had switched to, by `Alt+Tab`, a click on another monitor or a link on the panel, until you closed
  it by hand, and `Esc` pressed there went to the panel. It now closes by itself when another program
  comes to the front, and no longer opens over one if you switch right after pressing the hotkey.

### Fixed

- **`Esc` closes the panel right after a click in a min or max box.** For about two seconds after the
  click it did nothing, with the XP overlay or the remnant prices on.
- **An unidentified unique has its own picture.** Pale Sovereign's Demand was recognised and searched
  for, but shown and linked as a plain Diamond. The panel now draws the unique itself, as the game
  does, and **poe2db** and **wiki** open its pages.

## [1.1.0] - 2026-12-24

### Added

- **Prices beside every combination in a remnant's book.** While the book of rune combinations is
  open, a small plate on the page's left margin shows what each row's reward sells for: in Exalted
  Orbs, or in Divine Orbs from one Divine Orb up, the dearest row in gold. A grey **≈** marks a rough
  price. A skill gem's price comes from the trade site's listings, which PoE2 Oracle's server gathers
  once a day, so none of your own trade-site requests are spent on it. A random reward, such as any
  unique of a class, has no price of its own and gets a **?**. There is no hotkey and nothing to
  calibrate, it works at any resolution and with the client in any language, and it can be turned
  off in the settings, section **Price check**.

### Fixed

- **Cheap exchange items are no longer overpriced by a few odd trades.** The Currency Exchange trades
  in whole orbs, so a rune worth 4 Exalted Orbs bought for a Chaos Orb goes for the whole orb, worth
  12. In a quiet hour a handful of such trades pulled the price up several times over; they are left
  out now when the same item trades for a cheaper currency.

## [1.0.6] - 2026-12-20

### Fixed

- **A price check of an item with unrevealed modifiers searches how many of them it has.** The trade
  site counts unrevealed modifiers in one total; the price check searched none of them, so a Heart of
  the Well with five unrevealed desecrated modifiers was priced against every Heart, revealed ones
  with other modifiers too (report #28).

## [1.0.5] - 2026-12-17

### Fixed

- **A price check finds listings for buyout or in person when the instant-buyout search finds
  nothing.** The nothing-found panel offers one more search, "Buyout or In Person", for the same
  item among sellers in person too; it costs one trade search and only when pressed. Support gems
  like Hyrri's Draw had no instant-buyout listing and eight for buyout or in person (report #26).

## [1.0.4] - 2026-12-17

### Changed

- **Shields are searched among their own kind.** The trade site lists Tower Shields, Targes and
  Crest Shields apart since 17 December, and PoE2 Oracle now searches a shield among the shields
  of its kind instead of among all shields. A shield copied before 1.0 still searches every shield.

### Fixed

- **Damage taken from blocked hits while blocking.** A "You take #% of damage from Blocked Hits
  while Blocking" modifier is searched as a maximum now: less damage taken is the better roll, as
  it already was for "You take #% of damage from Blocked Hits".

## [1.0.3] - 2026-12-16

### Changed

- **A price check no longer sends that second search for prices in Exalted or Divine Orbs.** It
  spent two more requests on every page that gave reason to think cheaper listings in those two
  currencies, compared by the trade site at its own rates, lay beyond its first page — and the
  requests are what the trade site's limit counts. A check now always costs one search and one
  request for its listings. When the first page gives reason to think such listings lie beyond it,
  the panel says so under **Found: N** and names the way to look: Exalted or Divine in the price
  currency beside **Search** searches those listings alone, one search on your press.
- **No pauses the app invents itself.** PoE2 Oracle used to hold checks back on its own after
  several in a row, to stay under a limit the trade site never publishes. Now a check goes out at
  once, and the app pauses only when the site itself says so: when it refuses a request (429) and
  names the seconds to wait, the panel counts them down and the request is sent again by itself
  once the wait ends (up to two retries, then it says when to try again). Checks in a row are no
  longer slowed down by a guess; the trade site's ten-minute wait is served when it is actually
  given.

## [1.0.2] - 2026-12-16

### Fixed

- **Checks in a row running into the request limit.** After the first several checks in a row,
  PoE2 Oracle stopped a check it held back for its pace under the trade site's limit and asked you
  to try again in up to a minute, so checking items one after another kept running into the limit
  (player report #25). Now such a check waits by itself, counting the seconds down in the panel,
  and searches as soon as the pace allows. More checks also go through before any has to wait: the
  one more search for prices in Exalted or Divine Orbs gives way to the checks you make in a row, a
  check you leave while it waits — you check another item or close the panel — no longer sends its
  search later, and a search that has gone out gets its listings without waiting.

## [1.0.1] - 2026-12-15

### Fixed

- **A fractured item's fractured modifier.** A fractured item is searched among fractured
  listings, but its fractured modifier was often left out of the search, and when ticked it was
  searched whatever its kind, so the price came from items with anything fractured: a Jade Amulet
  with fractured +49 to Spirit was priced among fractured amulets whatever was fractured on them.
  Now a fractured item's fractured modifier is ticked in every profile, and with **Fractured
  only**, where a fractured item starts, it is searched as fractured. With **Fractured or not** or
  **Unfractured only** it is searched whatever its kind, as before.
- **Listings' fractured, desecrated and crafted modifiers.** The trade site lists them among a
  listing's explicit modifiers, and the item cards in the results showed them as explicit too. They
  now have their own colours, as in the game.
- **Pale Sovereign's Demand.** The unique jewel new in Path of Exile 2 1.0 prints its affinities
  as `Grants Lesser Menace Affinity(...)`, which PoE2 Oracle couldn't read, so its search left out
  what the jewel grants. They are read and searched now.

## [1.0.0] - 2026-12-11

### Added

- **Path of Exile 2 1.0.** The full release splits shields into three item classes, Tower Shields,
  Targes and Crest Shields, and earlier versions of PoE2 Oracle stop at "Couldn't read the item:
  unknown item class" on every one of them. PoE2 Oracle reads all three and searches them among
  shields, as before. Traps are searched in the trade site's new Trap category by their stats, like
  any other weapon, where they used to be searched by their base alone, and Prospero's Coin, the
  other new item class, is read too. The new league needs nothing from you: with **League** on
  **Auto**, searches go to Conquerors of Wraeclast, and a league picked by name that has ended
  gives way to it.

### Fixed

- **No prices after the trade site listed no leagues.** While the game's servers were down before
  1.0, the trade site answered with an empty league list for an hour and more. PoE2 Oracle kept
  that list, so for up to an hour after such an answer an app that had just started had no league
  and couldn't price anything. It now keeps the leagues it knew and asks the site again.

## [0.2.9] - 2026-11-30

### Changed

- **Updates no longer wait for the settings window.** An update used to go in only once none of
  PoE2 Oracle's windows was open, so it waited as long as **Settings** stayed open. Now only the
  price panel, a message to the developer and the pathofexile.com sign-in hold it. With
  **Settings** open, the app keeps what you typed, restarts in a moment and opens **Settings**
  again on the same section. The XP overlay never held an update and still doesn't.

## [0.2.8] - 2026-11-30

### Added

- **Anonymous statistics, which you can turn off.** PoE2 Oracle now tells its developer how it is
  used, under a random id of the installation that names no person, account or PC: for each day,
  the minutes it was open while Path of Exile 2 was running, how many prices it checked and which
  of its features were used, as numbers only, never an item, a price or any text. The uninstaller
  says once that the installation is gone. Turn it off with **Send anonymous statistics**, a new
  setting right under **Update automatically** in **General**, or with its box on the installer's
  privacy page; automatic updates work without it. An installation that had **Update
  automatically** off starts with it off too. Every number is listed in the
  [privacy policy](https://oracle.pushka.biz/guide/en/privacy.html#what-the-service-counts).

## [0.2.7] - 2026-11-29

### Fixed

- **The item class chip.** On currency, runes, uncut gems, gems, Inscribed Ultimatums and Baryas
  it showed the item's rarity, "Currency" or "Gem", instead of its class, and an item whose class
  the trade site has no category for, such as a quest item, had no class chip at all. It now shows
  the class as the item's copy names it: **Stackable Currency**, **Augment**, **Inscribed
  Ultimatum**, **Quest Items** and so on.

## [0.2.6] - 2026-11-29

### Added

- **Sorting the listings.** The headers **Price**, **iLvl** and **Listed** sort the table: a first
  click sorts from the cheapest, the highest item level or the newest listing, and a second click
  reverses it. Every price check starts sorted by price, cheapest first.

### Fixed

- **Listings out of price order.** The table kept the trade site's order, and the site compares
  currencies at rates of its own that disagree with the Currency Exchange's: it listed 3 Vaal Orbs,
  then 5 Exalted Orbs, then 4 Vaal Orbs, while a Vaal Orb was worth about 7 Exalted Orbs. The rows
  are now sorted by what each price is worth at the exchange's rates, the ones the **≈** next to a
  price shows.
- **Cheaper listings on later pages.** For the same reason a listing priced in Exalted or Divine
  Orbs could be worth less than everything in the table and still sit on a later page that PoE2
  Oracle doesn't fetch. When the first 10 listings suggest that, it makes one more search for
  prices in Exalted or Divine Orbs, adds what it finds and says so under **Found**. That search
  never makes the table wait and never takes from the trade site's request limits what your next
  check needs.

## [0.2.5] - 2026-11-29

### Fixed

- **Inscribed Ultimatums and Djinn Baryas.** PoE2 Oracle searched them by their name alone, so
  the Item Level row it offered went into no search, and an area level 80 ultimatum was priced
  among ultimatums from area level 66 up (player report #23). They are now searched by their Area
  Level, from the item's own up: that is the level of the trial, which the game stops at 80 while
  the item level goes on, and their price follows it. The Area Level row is ticked from the start,
  and the profile select, which had nothing to set for them, is gone. An item searched by its
  exact name no longer lists rows its search wouldn't use.

## [0.2.4] - 2026-11-23

### Fixed

- **Russian boots.** The game now calls the boots item class «Сапоги» in Russian, where it used
  to say «Обувь», and PoE2 Oracle didn't know the new name: every Russian boot stopped at "unknown
  item class «Сапоги»" (player report #21). Both names are read now.
- **Russian items while "Game client language" is set to English.** PoE2 Oracle took the game
  client's language from that setting rather than from the item itself, so with the setting on
  English it read a Russian item as English and gave up: "Couldn't read the item: only the English
  and Russian game clients are supported" (player report #21). It now reads every item in the
  language the game copied it in, whatever the setting says.

## [0.2.3] - 2026-11-22

### Fixed

- **Prices after a VPN or proxy is turned off.** PoE2 Oracle read the proxy server Windows is set
  to use only once, when it started, and kept to it. If a proxy was on as it started — a VPN
  program's, say — it went on sending every request to that proxy after it was turned off and
  nothing answered there: every price check failed with "Can't reach the trade site" and "No
  connection could be made because the target machine actively refused it. (os error 10061)" until
  PoE2 Oracle was restarted, while the browser reached the trade site (player report #20). PoE2
  Oracle now follows the Windows proxy setting as it changes, the way the browser does: through the
  proxy while it's on, directly once it's off.

## [0.2.2] - 2026-10-31

### Fixed

- **Expedition tablets with one buried Strongbox or one Vaal Relic.** A tablet whose modifier rolled
  1 of 1 to 2, such as "Expeditions contain 1 buried Strongbox in Map" or "Expeditions contain 1
  Vaal Relic in Map", showed that line as unread, and the panel had no row for it: the trade site
  words these modifiers only with the 1 in their text, while the game's advanced copy prints the
  roll with its range, "1(1-2)". The line is read now and searched as present, which finds the
  tablets that have it.

## [0.2.1] - 2026-10-25

### Fixed

- **Numbers written into a modifier's text.** A modifier whose text has a number of its own besides
  the roll, such as the 100 in Prism Guardian's "1% increased Spirit Reservation Efficiency of Buff
  Skills per 100 Maximum Life", was searched at the mean of the two: at least 50.5, and the shield
  found no listing at all (player report #19). Only the rolled number counts now: the row searches
  at least 1, and the shield finds 982 listings. A modifier with no rolled number, such as
  Goregirdle's "Defend with 200% of Armour", was searched at least at the number in its text, which
  the trade site doesn't keep for it; its row is now searched as present, without a number.
  Goregirdle, Brutus' Lead Sprinkler and Doryani's Prototype found nothing either, and now find
  their listings.

## [0.2.0] - 2026-10-21

### Added

- **A key for a regular expression.** A saved regular expression can have a key of its own now:
  press it and its text goes into the game's stash search, the way a quick action's key types its
  text. The key works while the game is in front, like every other key of the app. A regular
  expression without a key can be copied to the clipboard from the settings, and pasted into the
  game's search box by hand.

### Changed

- **The price panel's regular expressions picker is gone.** In 0.1.20 the price panel's title bar
  had a button marked `.*` that listed the saved regular expressions and typed the one you picked
  into the game's stash search. It only confused people: a regular expression now goes in by a key
  of its own, or by the settings' **Copy to clipboard**.

## [0.1.20] - 2026-10-21

### Added

- **Regular expressions you saved.** A player asked for a way to save the regular expressions he
  searches his stash with and pick one at once (player report #17). The settings window has a new
  section, **Regular expressions**: each entry has a name and the search string, up to 64 of them.
  The price panel's title bar has a button marked `.*` that lists them, and picking one types it
  into the game's stash search, the way a Stash quick action does: Ctrl+F, the text, Enter.

### Changed

- **Waystones are searched by their properties.** A waystone was searched by its tier alone, its
  properties offered unchecked: a corrupted tier-15 rare with +67% item rarity and +140% waystone
  drop chance was compared with over 10,000 listings. Its item rarity, pack size, monster
  effectiveness and rarity and waystone drop chance are now searched as minimums, and so is how
  many modifiers it has (**8 Modifiers**): that waystone's search finds a few dozen listings
  instead of more than 10,000.

- **Searches take the trade site's invisible request limit into account.** Besides the limits the
  site publishes in its answers' headers, it keeps one it shows nowhere, and checking many items
  quickly can reach it while every published window stands at a third of its cap: then the site
  refuses the next request and asks for ten minutes of no searches at all (player report #18). The
  app now counts its own searches and listing fetches in a row; once they run 20 deep, it holds
  searches back until the pace can carry them, saying what it is doing instead of letting the site
  refuse.

## [0.1.19] - 2026-10-19

### Fixed

- **Mageblood's legacies.** A Mageblood was searched among belts with its legacies among any
  others, and how many copies of a legacy it has didn't count: one with Legacy of Quicksilver three
  times and Legacy of Gold took 343 listings, most with other legacies. Now each legacy's row
  searches at least the belt's copies (**Legacy of Quicksilver ×3**), and a new checked row, **No
  other Mage's Legacies**, leaves out belts with a legacy yours lacks: that belt finds the 11
  listings with the same four legacies. Lower a row's copies or uncheck that row to compare more
  widely.

## [0.1.18] - 2026-10-18

### Fixed

- **Fractured listings.** The search of an unfractured item took fractured listings too, and on
  the trade site they are no rarity: for an unfractured Absent Amulet with +3 to Level of all Spell
  Skills and open affixes, 522 of the 562 listings it found were fractured, listed from 1 divine,
  while unfractured ones like it were listed from 175. A fractured modifier can't be changed, so
  fractured items sell at other prices. Now an unfractured item is searched among unfractured
  listings and a fractured one among fractured ones, and a fractured item's chip row has a list
  like corruption's: **Fractured only**, where it starts, **Unfractured only** or **Fractured or
  not**.

## [0.1.17] - 2026-10-17

### Fixed

- **Raised modifiers.** A jewel's increased Effect of Suffixes or Prefixes, or a catalyst's quality
  on a ring or amulet, raises the values of the modifiers it covers, and the trade site lists the
  raised values. The price check searched the rolls the game's copy prints before the raise: a
  jewel with 53% increased Effect of Suffixes was searched from 19% Critical Spell Damage Bonus
  where it has 29%, among 33 listings rather than 7. Raised modifiers are now searched at the values
  the item has, and their sliders, tier hints and **Tier minimum** are raised too. The crafted
  Effect of Suffixes row itself, which rolls in a range, now has a minimum as well, rather than only
  asking for the modifier.

## [0.1.16] - 2026-10-13

### Fixed

- **Mageblood's legacies.** The four legacies of a Mageblood (**Legacy of Diamond** and the like)
  were unread lines: they couldn't be checked, and the search took every Mageblood, 5130 listings
  where one with the same four legacies has 2. They are now read as the trade site lists them and
  checked like the other rows. The game copies them with the range of their options after them,
  `(Amethyst-Topaz)`; any modifier it copies that way is read the same.

## [0.1.15] - 2026-10-12

### Added

- **Sanctification is a list too.** A sanctified item was searched among sanctified listings only,
  and nothing in the panel changed that. Its chip row now has a list like corruption's: **Sanctified
  only**, where it starts, **Unsanctified only** or **Sanctified or not**. Picking one searches again
  at once.

## [0.1.14] - 2026-10-12

### Added

- **Which unique it is, by its art.** An unidentified unique's text names only its base. Where the
  base has several uniques, the price check now tells which one it is by its art under the cursor
  and searches that unique's unidentified listings at once; the **Unique:** chip names it. When the
  art doesn't settle it (two uniques look alike, or something covers the item), the panel asks,
  likeliest first, and searches nothing until you answer. The chip's list still picks another one;
  it no longer has **any**, which searched every unique of the base together.

### Fixed

- **Weapons with chaos damage.** A weapon's chaos damage line went unread, so its total DPS
  counted only its physical and elemental damage, and the search for it went among far weaker
  weapons: Widowhail's 82 DPS was searched from 19. Total DPS now counts chaos damage, as the trade
  site does.
- **Pictures of uniques.** Prism of Belief and Blackflame showed art the game no longer draws,
  Loreweave, Runeseeker's Call and The Master's Reach showed none, and Reverie and Splinter of
  Lorrata were unknown, so they had no poe2db and wiki links either. They now show the art the trade
  site shows.

## [0.1.13] - 2026-10-12

### Changed

- **Rarity and corruption are lists.** The rarity and corruption chips open a list of every
  option: **Normal**, **Magic**, **Rare** or **Any Non-Unique**, and **Uncorrupted only**,
  **Corrupted only** or **Corrupted or not**. A click used to switch only between two, so a
  corrupted item couldn't be priced among uncorrupted listings. Picking an option searches again
  at once.

### Fixed

- **Hints over open lists.** The hint of the league, profile and unique selects showed up over the
  list the select had just opened, covering its first options. It now stays away while the list is
  open.

## [0.1.12] - 2026-10-12

### Added

- **Which unique an unidentified one is.** An unidentified unique names only its base, so it was
  priced among every unique of that base: an unidentified The Adorned among Megalomaniacs, from 1
  exalted where it starts at 1000 divine. Where a base has several uniques, the new chip
  **Unique** lists them: pick the one your item is, as its art shows, and the search finds only
  unidentified listings of that unique.

## [0.1.11] - 2026-10-11

### Fixed

- **A charm's duration and a jewel's mana on kill.** A charm's "increased Duration" was searched
  as a flask's, which no charm has, so a unique charm such as Forsaken Bangle found nothing. A
  jewel's "Recover #% of maximum Mana on Kill" was searched as the one other items carry, which no
  jewel has. Each is now searched as the trade site files it for that kind of item.

## [0.1.10] - 2026-10-11

### Fixed

- **Fractured, desecrated and crafted modifiers.** Their rows found only listings with the same
  modifier fractured, desecrated or crafted too, which left most offers out. They now find the
  modifier whatever its kind, as the trade site's own explicit filter does. The **Crafting base**
  profile still searches a fractured modifier as fractured, which is what a base is bought for.
  Hover the row's label to see which.
- **A corrupted unique's changed value.** A unique modifier that corruption moved off its fixed
  value, such as Adonia's Ego's "+2(3) to Level of all Spell Skills", had no row; it has one now,
  searched from the item's own value.
- **Cultivated uniques.** A unique changed by a Vaal Cultivation Orb and one it didn't change were
  priced together, though their modifiers and prices differ: an uncultivated The Adorned was priced
  among cultivated ones, at a few divines instead of hundreds. Each is now searched among its own
  kind.

## [0.1.9] - 2026-10-11

### Fixed

- **Item level of high-level items.** An item above item level 82 (81 for wands and staves) had
  its item level row read 82, as an item level 83 sceptre's did. The row now shows the item's own
  level. The search still starts at 82, as no modifier on such items needs a higher item level, and
  the minimum's box says so on hover.

## [0.1.8] - 2026-10-06

### Added

- **Quality on every item.** A weapon, armour piece, ring or amulet with quality now lists its
  quality among the price panel's filters, unchecked: tick it to find items with at least as much.
  That includes a catalyst's quality on jewellery, such as "Quality (Attack Modifiers): +62%". The
  trade site's quality filter can't tell the kinds of quality apart, so it finds any kind.

### Fixed

- **Critical hit chance keeps its decimals.** A weapon with 12.52% critical hit chance showed and
  searched 12%; now it's 12.52%.
- **Physical DPS on weapons with elemental damage.** A weapon whose physical damage was under two
  thirds of its total, like a spear with added lightning damage, hid its **Physical DPS** filter.
  Now it's listed whenever physical damage is at least 15% of the total, as elemental DPS already
  was.
- **Links in What's new.** An address in a change no longer breaks in the middle across two lines:
  links read as words and open in your browser.

## [0.1.7] - 2026-10-06

### Added

- **A click outside closes the panel, if you want.** A new setting, **Close on a click outside** in
  the settings' **Price check** section, lets a click anywhere in the game outside the price panel
  close it, as Esc does; the click itself still reaches the game. It's off by default, so the panel
  still closes only with Esc or its ×.
- **What's new in the settings.** A new last section of the settings, **What's new**, lists every
  version's changes, newest first, in the app's language, and marks the version you have.
- **A scrollbar in the settings.** A section longer than the window shows a scrollbar on its right,
  so you can see there is more below and drag it.

## [0.1.6] - 2026-10-01

### Fixed

- **The XP plate knows your level again after a restart.** If a character had gained levels lately,
  the plate showed "next level in" instead of the level after you restarted the app or logged in.
  Now the level shows right away. The app also saves the XP bar more often, so even a sudden
  shutdown hardly throws it off. And if the plate still shows "next level in", the level appears as
  soon as you reach the next one.

## [0.1.5] - 2026-09-30

### Added

- **Update automatically, right on the installer's first page.** You can turn it off
  there, before the app ever starts, and it stays off until you turn it back on in the
  settings. With it off the app stays offline and never updates itself.

## [0.1.4] - 2026-09-30

### Changed

- **Starts, installs and updates are counted, as numbers only.** While **Update
  automatically** is on, the app tells oracle.pushka.biz when it starts, whether this is a
  fresh install, and your interface language, so these can be counted. No name, address or
  id is kept, and with **Update automatically** off nothing is sent. The installer's
  privacy page and the guide say what is counted.

### Fixed

- **The XP plate shows your level again after a restart or a login.** After a restart or a
  login the plate often didn't know your level and showed "next level in" until your next
  level-up, which at high levels takes days. Now it works out your level on its own and shows
  it right away. If it can't tell which character you're on, it still shows "next level in"
  until your next level-up.

## [0.1.3] - 2026-09-29

### Fixed

- **A light on the game's XP bar no longer inflates your levelling speed.** A warm light in
  the scene could make the overlay misread the empty part of the bar as filled and count the
  difference as experience: a player at level 93 saw +186%/h where the real rate was about
  +40%/h. The overlay now reads the bar correctly through such light, and leaves a reading it
  isn't sure of alone.

## [0.1.2] - 2026-09-29

### Fixed

- **Automatic updates no longer give up on a slow download.** If the installer was slow to
  start arriving, while an antivirus checked it, say, or on a slow connection, the app
  abandoned the update and kept retrying with the same result. Now it waits. Versions 0.1.0
  and 0.1.1 still give up: if yours keeps saying "Couldn't update to version 0.1.2" in its
  settings, download this version from [oracle.pushka.biz](https://oracle.pushka.biz/) and
  install it once by hand.

## [0.1.1] - 2026-09-28

### Added

- **Extra logging for the XP overlay,** to help track down a wrong levelling speed. How to
  turn it on is in CONTRIBUTING.

### Fixed

- **Resting the pointer on the game's XP bar no longer inflates your levelling speed.**
  Holding the pointer over the bar for its tooltip made the overlay read it as nearly full
  and count that as experience: a player at level 93 saw +250-350%/h for half an hour. The
  overlay now ignores the bar while the pointer is on it.
- **Other brief misreadings of the bar no longer count as experience.** A sudden jump or
  drop now has to hold for a moment before it counts, so a one-off misread that corrects
  itself changes nothing. A level-up the game reports still counts at once.

## [0.1.0] - 2026-09-27

The first public release, on [oracle.pushka.biz](https://oracle.pushka.biz/). The installer isn't
digitally signed yet, so Windows may say "Windows protected your PC": click **More info**, then
**Run anyway**.

### Added

- **Price check on `Ctrl+E`.** Point at an item in your inventory, your stash or a vendor's window
  and press the hotkey (you can change it). A panel opens next to the inventory with the cheapest
  similar listings on the official trade site: price, item level, seller and how long ago each was
  listed. Hover a listing to see it the way the game's tooltip shows it. Both the English and the
  Russian game client work: the search goes to the trade site in the item's language. Drag the
  panel aside, and it opens there next time.
- **Filters you can adjust.** Each of the item's modifiers is a row with its tier and the range to
  search. Search profiles pick the rows for you: **Quick price** (up to four of the most valuable
  modifiers), **Exact match**, **Broad −10%** and **Crafting base**. One click widens or narrows the
  search: the item's base or its whole class, its rarity, corrupted items, which sellers (instant
  buyout by default) and the currency of the price. When nothing is found, the panel offers a
  broader search.
- **Currency Exchange prices.** Currency, omens, runes, essences and everything else on the
  exchange get a market card priced from GGG's own hourly record of the exchange's trades: the
  value in divine, exalted and chaos orbs, a seven-day chart from poe2scout, the hourly volume and
  what your stack is worth. An item nobody has traded lately shows poe2scout's price instead.
- **Unique item prices** from poe2scout, next to the trade search.
- **The league on the panel,** with the Divine Orb's price in Exalted Orbs beside it; a click
  switches the league.
- **Links** to poe2db, the wiki and Craft of Exile. The Craft of Exile link opens the item in its
  crafting simulator with the base, item level, rarity and modifiers already set, from the Russian
  client too.
- **Whispers.** A click on the listing of a seller who trades in person copies the trade site's
  whisper for the game chat.
- **Waystone marks.** Mark a waystone's modifiers as danger, caution or wanted, and every waystone
  you check later shows them.
- **Vendor gamble offers** are recognised: instead of searching, the panel says the item is
  revealed only after you buy it.
- **Sign-in to pathofexile.com, optional,** on the site's own page, in a window of the app. It adds
  your private leagues to the league menus by themselves, the **sum** filter rows, and the trade
  site's **To hideout** and **Whisper** buttons on listings. The app never sees your password: it
  keeps only the site's session, in Windows Credential Manager.
- **The trade site's limits respected.** After the site refuses a search, the app sends it nothing
  until the lockout ends, and the panel says when to try again.
- **XP overlay** on the game's HUD, in its own frames and colours. Above the flask panel: how fast
  you level, in percent of a level per hour, and the time to the next level. Above the skill panel:
  a timer for the current map, with the map's experience and your average map time. Time in towns
  and hideouts stays out of the levelling speed: there its plate dims and shows only how much of
  the level you have. The plates step aside when a game tooltip covers them and let your clicks
  through to the game, except on the ⚙ that opens the settings.
- **Quick actions:** up to 12 keys of your choice that send a chat command (`/hideout`,
  `@last thanks`) or type a stash search. One press, one command.
- **Settings** for the league, the hotkeys, the quick actions, the default sellers, the interface
  scale (80 to 150%), the XP overlay, starting with Windows and updates. Warnings at the top say
  what keeps price checks from working: the game in exclusive Fullscreen or run as administrator,
  or another program holding the game's item-copy keys.
- **English and Russian interface,** in the game client's language by default.
- **A tray icon, a taskbar button or both,** as you choose; a click opens the settings.
- **A welcome after installing and a short tour** of the league setting, a first price check, the
  price panel and the XP overlay. Settings → Help → **Tutorial** shows it again.
- **Automatic updates** from oracle.pushka.biz. A new version or new item data installs by itself
  within minutes of its release, once none of the app's windows is open, and a plate over the game
  says so after the restart. Nothing runs unless it carries the developer's signature and arrived
  whole. **Update automatically** in the settings turns updates off.
- **Reports to the developer** from a window of the app, with no account: a problem, an idea, or
  an item read or priced wrong, with the item's text and a diagnostics report if you like. After a
  crash, the next start opens this window with what the app reported attached. Without the app, the
  [form on the site](https://oracle.pushka.biz/report.html) takes a problem or an idea.
- **Installer** for your Windows user, with no administrator rights needed: a Start menu shortcut
  and, if you like, a start with Windows. Its first page says what the app sends over the internet
  and links the privacy policy. Uninstalling keeps your settings unless you tick **Settings and
  cache**.

<!-- ANCHOR_END: releases. The version links stay below it, off that page: mdBook can't draw a heading that is a link. -->
[1.1.13]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.13
[1.1.12]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.12
[1.1.11]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.11
[1.1.10]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.10
[1.1.9]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.9
[1.1.8]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.8
[1.1.7]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.7
[1.1.6]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.6
[1.1.5]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.5
[1.1.4]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.4
[1.1.3]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.3
[1.1.2]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.2
[1.1.1]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.1
[1.1.0]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.1.0
[1.0.6]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.6
[1.0.5]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.5
[1.0.4]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.4
[1.0.3]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.3
[1.0.2]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.2
[1.0.1]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.1
[1.0.0]: https://github.com/mttzzz/poe2-oracle/releases/tag/v1.0.0
[0.2.9]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.9
[0.2.8]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.8
[0.2.7]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.7
[0.2.6]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.6
[0.2.5]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.5
[0.2.4]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.4
[0.2.3]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.3
[0.2.2]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.2
[0.2.1]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.1
[0.2.0]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.2.0
[0.1.20]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.20
[0.1.19]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.19
[0.1.18]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.18
[0.1.17]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.17
[0.1.16]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.16
[0.1.15]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.15
[0.1.14]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.14
[0.1.13]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.13
[0.1.12]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.12
[0.1.11]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.11
[0.1.10]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.10
[0.1.9]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.9
[0.1.8]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.8
[0.1.7]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.7
[0.1.6]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.6
[0.1.5]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.5
[0.1.4]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.4
[0.1.3]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.3
[0.1.2]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.2
[0.1.1]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.1
[0.1.0]: https://github.com/mttzzz/poe2-oracle/releases/tag/v0.1.0
