# Remnant prices

![A remnant's book of rune combinations with a price plate to the left of each row](../images/en/remnants.webp)

In Path of Exile 2's Expedition, a remnant opens a book on the left of the screen that lists rune
combinations: each row shows its runes and the name of the reward. The game titles the book
**Runeshape combinations**. While it is open, PoE2 Oracle puts a small plate beside each row with
what that reward sells for. The plates stand on the page's left margin, left of the runes: at the
book's right edge the game opens its tooltips, and there they would be in each other's way.

## When the plates appear

By themselves: there is no hotkey, no area to select and nothing to calibrate. Open the book and
they are there. They go when the book closes, when the game is no longer the window in front, or
when PoE2 Oracle's own price panel covers them. A tooltip the game opens over the rows leaves them
alone: a plate goes only while its whole row is covered.

The plates also show in the book of all known combinations, the one with tabs and a search box, and
follow it as you scroll. Any screen resolution and a game client in any language will do: the app
reads the rune drawings of each row, not the text.

## Reading a plate

A plate has the price on top and the currency's icon under it. The price is for the whole reward. When
the reward is several pieces, the icon stands beside the price, and under them is what makes it up:
**3×14.6** is three pieces at 14.6 each. The price is in Exalted Orbs, or in Divine Orbs from one
Divine Orb up.

| On a plate | Meaning |
|---|---|
| A gold plate | The dearest of the rows on screen |
| **≈** before a grey number | A rough price: fewer than 20 of the item changed hands in the hours it was priced from, or it is the price of a [skill gem](#skill-gems), which comes from the trade site's listings, not from deals |
| **—** | No price: nobody traded or sells the reward lately, or it can't be sold, like a quest item. If the prices didn't load, every row says so, or every skill gem; open the book again and they're asked for anew |
| **?** | The reward is random (any unique of a class, random currency, an uncut gem without a level), so it has no price of its own |
| **0.8–2.5** | The same runes make two rewards: the book has a row for each, and the app can't tell which of the rows is which, so both say both prices |
| **0.8–?** | Two rewards again, and the other one has no price |

## Where the prices come from

Everything but skill gems is priced from the Currency Exchange: the same hourly record of GGG's that
the price check prices currency, runes and the like from, and poe2scout fills in what the last hours
didn't trade. So a price tells what the reward went for over the last hours of trading, not this very
minute. How the record works and how fresh it is:
[Currency and exchange items](price-check.md#currency-and-exchange-items).

### Skill gems

The Currency Exchange doesn't trade cut skill gems and no price site lists them, so a gem's price
comes from the listings on the trade site: what sellers ask, not what was paid, hence the **≈**. It
is the asking price of the fifth cheapest seller, or of the middle one when there are fewer: the very
cheapest listings are often a mistake or bait. PoE2 Oracle's server asks the trade site about every
gem a remnant can give once a day, for all players at once; the app asks
[oracle.pushka.biz](privacy.md#what-is-sent-where) for these prices when an open book shows a gem, and
keeps the answer for six hours. So your own limit of requests to the trade site isn't spent on gems.

The gems' prices are gathered in the current league and its hardcore version. In Standard and
Hardcore every gem gets a **—**; in a private league the prices are those of the league it was made
from, like the exchange's.

## What it needs

The game in **Windowed Fullscreen** or **Windowed** mode, like everything PoE2 Oracle draws over
the game: over exclusive Fullscreen, Windows shows no other programs. To read the book the app only
looks at the screen (see [Privacy](privacy.md#what-it-reads-on-your-computer)): it types and clicks
nothing in the game, and doesn't touch the game's memory or files.

## Turning it off

The plates are on by default. Their switch is **Runeshape combination prices** in the
[settings](settings.md#remnants), section **Price check**, group **Remnants**.

## If the plates don't show

1. **Is the game in Windowed Fullscreen or Windowed mode?** Over exclusive Fullscreen nothing shows;
   the settings window warns about that at the top.
2. **Is the game the window in front, with the price panel away from the book?** The panel hides the
   plates it covers.
3. **Is Runeshape combination prices on** in the [settings](settings.md#remnants)?
4. **Is it only one of the rows?** Move the pointer away from the book: a row that the game's tooltip
   has covered since the book opened hasn't been read yet. Right after a game patch, a combination
   may also be newer than the app's game data, which updates by itself.
5. Still nothing? [Report a problem](report.md): in the settings, section **Help**, click **Write to
   the developer**. Leave **Attach diagnostics** on: it tells the developer the size of the game
   window and the display mode.
