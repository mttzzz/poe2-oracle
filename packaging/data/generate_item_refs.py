#!/usr/bin/env python3
"""Builds crates/poe2-oracle/assets/data/item-refs.tsv: every game item by kind, English
reference name, Russian name and art, and for a base Craft of Exile crafts, the game's own ids of
the bases so named and of their implicits' stats.

The names are the game's own, from its tables on the patch CDN, so a patch's new and renamed items
need nobody else's export: a base's or a gem's from BaseItemTypes, a unique's from Words, in both
languages. The items are those of Exiled Exchange 2's item database
(renderer/public/data/{en,ru}/items.ndjson, MIT, https://github.com/Kvan7/Exiled-Exchange-2), less
the ones the game has no name for any more, after them those only the trade site lists
(GET /api/trade2/data/items), and after those the game's other rune-worked bases (Runeforged and
Runemastered ones, which the site lists once somebody has put one up for sale) and the items its
Currency Exchange takes that nothing else lists. Where the game has several items of one English
name, their Russian names are those the Russian trade site lists, a row each; an item it lists none
of keeps the database's Russian name if the game has it, or takes the game's first.
An item the Russian site has renamed ahead of the client gets a second row with the site's name
(`renamed_on_site`): the client's copy carries the one, the site searches by the other.

An art URL can't be made up: it holds a hash the CDN checks. But it names the game's art file and
the item's size, so an item takes any known URL of its own file at its own size: the database's
for whatever item it is, the exchange list's (GET /api/trade2/data/static) or one of the trade
site's listings (`item-art.txt`). A Runeforged base is drawn as its plain one. An item whose file no
URL names keeps the database's art, if any (`%NOT_FOUND%` is none). Art URLs are stored without the
CDN prefix every one of them shares; `crate::item_refs` puts it back. The uniques in
`unique-art.tsv` take their art and Russian name from it (the trade site's, where the database has
none, stale ones or their base's art), and are added when nothing else lists them. A unique drawn
differently on its bases gets each art, space-joined, the one the panel shows first. A unique whose
art is none of the files the game's own stash tab of uniques draws it with (UniqueStashLayout) is
printed: it needs a line there.

The bases' ids and implicits come from the game's base item and mod tables as RePoE exports them
(base_items.json and mods.json, https://repoe-fork.github.io/poe2/; RePoE is MIT, the data belongs
to Grinding Gear Games), a line keyed by the trade stats EE2's stat database (en/stats.ndjson) or
the trade site's own list of stats names.

The fifth field lists, space-joined, every released base of the row's English name in the item
classes Craft of Exile's item groups cover (`CRAFTED_CLASSES`; bases for sale nowhere and `[DNT]`
placeholders left out): its metadata id, then for each implicit `;` and the trade stats of its
lines -- comma-joined, a line two stats print alike giving both joined by `|`, `?` for a line
neither prints -- and, when the item's text gives each of the implicit's stats its roll, `=` and the
line printing each stat in the game's order of them (line indexes, a line of two numbers twice:
the order mod-tiers.tsv's `generate_mod_tiers.py` explains). Bases sharing a name (`Two-Stone
Ring`, one per pair of resistances) are told apart by their implicits.

Usage (from the repo root, inside the lane):
    python3 packaging/data/generate_item_refs.py <EE2 renderer/public/data dir> <RePoE data dir> \\
        <game tables dir> <trade site lists dir>

The game tables are what pathofexile-dat writes for `game-tables.json` (its `tables` folder); the
trade site's lists are items-en.json, items-ru.json, static.json and stats.json (CONTRIBUTING.md,
"Regenerating the data tables").
"""

import base64
import json
import sys
from collections import defaultdict
from pathlib import Path

from generate_cx_ids import exchange_items
from generate_mod_tiers import load_forms, load_json, load_ndjson, printed_lines

ICON_PREFIX = "https://web.poecdn.com/gen/image/"
KINDS = {"GEM": "gem", "ITEM": "item", "UNIQUE": "unique"}
# The game's item classes of the gems; every other base is an `item`.
GEM_CLASSES = {"Active Skill Gem", "Support Skill Gem", "Meta Skill Gem"}
OUT = Path(__file__).resolve().parents[2] / "crates/poe2-oracle/assets/data/item-refs.tsv"
# Uniques whose art the database lacks or gets wrong, and the few it doesn't list: their names and
# art as the trade site shows them (see the file's own comment).
UNIQUE_ART = Path(__file__).with_name("unique-art.tsv")
# Art URLs of the other items' files that neither the database nor the exchange list names.
ITEM_ART = Path(__file__).with_name("item-art.txt")
# RePoE's item classes (`base_items.json`'s `item_class`) of Craft of Exile's item groups: body
# armours, boots, charms, flasks, gloves, helmets, jewels, jewellery, offhands, one- and two-handed
# weapons, relics, tablets and waystones (its strongboxes are no items).
CRAFTED_CLASSES = {
    "Body Armour",
    "Boots",
    "UtilityFlask",
    "LifeFlask",
    "ManaFlask",
    "Gloves",
    "Helmet",
    "Jewel",
    "Amulet",
    "Ring",
    "Belt",
    "TowerShield",
    "Targe",
    "CrestShield",
    "Buckler",
    "Focus",
    "Quiver",
    "Claw",
    "Dagger",
    "Wand",
    "One Hand Sword",
    "One Hand Axe",
    "One Hand Mace",
    "Sceptre",
    "Spear",
    "Flail",
    "Bow",
    "Staff",
    "Two Hand Sword",
    "Two Hand Axe",
    "Two Hand Mace",
    "Warstaff",
    "Crossbow",
    "Talisman",
    "Relic",
    "TowerAugmentation",
    "Map",
}


def implicit_field(mod, forms):
    """An implicit's lines -- the stats the parser resolves them into (`printed_lines`) -- by
    their trade stats, then `=` and the line printing each of its stats when every line rolls a
    number and they number its stats."""
    lines = printed_lines(mod["text"] or "", forms)
    counts = [len(line.rolls) for line in lines]
    field = ",".join("|".join(line.hashes) if line.hashes else "?" for line in lines)
    if all(line.hashes for line in lines) and all(counts) and sum(counts) == len(mod["stats"]):
        field += "=" + ",".join(str(line) for line, count in enumerate(counts) for _ in range(count))
    return field


def crafted_bases(ee2_dir, repoe_dir, trade_dir):
    """Each English base name's bases, as the fifth field writes them."""
    forms, _ = load_forms(ee2_dir, trade_dir, ("implicit", "explicit"))
    mods = load_json(Path(repoe_dir) / "mods.json")
    bases = defaultdict(list)
    for base_id, base in load_json(Path(repoe_dir) / "base_items.json").items():
        if (
            base["item_class"] not in CRAFTED_CLASSES
            or base["release_state"] != "released"
            or "not_for_sale" in base["tags"]
            or base["name"].startswith("[DNT]")
        ):
            continue
        implicits = (implicit_field(mods[mod_id], forms) for mod_id in base["implicits"])
        bases[base["name"]].append(";".join([base_id, *implicits]))
    return {name: " ".join(sorted(entries)) for name, entries in bases.items()}


def unique_art():
    """`unique-art.tsv`: each unique's English name -> (Russian name, its arts space-joined), `-`
    being none."""
    art = {}
    for line in UNIQUE_ART.read_text(encoding="utf-8").splitlines():
        if not line or line.startswith("#"):
            continue
        en, ru, icon = line.split("\t")
        if " " in icon:
            sys.exit(f"{UNIQUE_ART}: {en}'s art holds a space")
        russian, icons = art.get(en, (ru, ""))
        if russian != ru:
            sys.exit(f"{UNIQUE_ART}: {en} is {russian} and {ru}")
        art[en] = (ru, "" if icon == "-" else f"{icons} {icon}".strip())
    return art


def dds_files(english):
    """The art file of each ItemVisualIdentity row, as an art URL names it."""
    return [
        row["DDSFile"].removeprefix("Art/").removesuffix(".dds")
        for row in load_json(english / "ItemVisualIdentity.json")
    ]


def named_bases(english):
    """Every row of BaseItemTypes with its kind and English name."""
    classes = [row["Id"] for row in load_json(english / "ItemClasses.json")]
    return [
        (("gem" if classes[row["ItemClass"]] in GEM_CLASSES else "item", row["Name"]), row)
        for row in load_json(english / "BaseItemTypes.json")
    ]


def game_items(tables_dir):
    """The game's named items by kind and English name: their Russian names and their art files
    with the item's size (`("2DItems/Rings/...", 1, 1)`), each in the table's order."""
    english, russian = Path(tables_dir) / "English", Path(tables_dir) / "Russian"
    files = dds_files(english)
    ru_names = {row["Id"]: row["Name"] for row in load_json(russian / "BaseItemTypes.json")}
    items = defaultdict(lambda: ([], []))
    for item, row in named_bases(english):
        names, arts = items[item]
        names.append(ru_names[row["Id"]])
        if row["ItemVisualIdentity"] is not None:
            arts.append((files[row["ItemVisualIdentity"]], row["Width"], row["Height"]))
    # Words holds more than the uniques' names, so a unique is only ever looked up in it.
    for en, ru in zip(load_json(english / "Words.json"), load_json(russian / "Words.json")):
        items["unique", en["Text2"]][0].append(ru["Text2"])
    return items


def unique_files(tables_dir):
    """The art files the game's stash tab of uniques draws each unique with, by its English name.
    The tab leaves a few out: tablets, relics."""
    english = Path(tables_dir) / "English"
    names, files = [row["Text2"] for row in load_json(english / "Words.json")], dds_files(english)
    drawn = defaultdict(set)
    for row in load_json(english / "UniqueStashLayout.json"):
        drawn[names[row["WordsKey"]]].add(files[row["ItemVisualIdentityKey"]])
    return drawn


def art_file(url_tail):
    """The game's art file an art URL draws and the item size it draws it at, which the URL's first
    part holds: `[25,14,{"f":"2DItems/Rings/...","w":1,"h":1,"scale":1,"realm":"poe2"}]`."""
    packed = url_tail.split("/")[0]
    drawn = json.loads(base64.urlsafe_b64decode(packed + "=" * (-len(packed) % 4)))[2]
    return drawn["f"], drawn.get("w", 1), drawn.get("h", 1)


def trade_entries(path):
    """Every entry of a trade site list (`{"result": [{"entries": [...]}, ...]}`) with its group."""
    return [(group["id"], entry) for group in load_json(path)["result"] for entry in group["entries"]]


def russian_names(names, listed, database):
    """The Russian names an item goes by among the game's `names` of its English one: those the
    trade site lists, else the database's if it is one, else the game's first."""
    on_site = [name for name in dict.fromkeys(names) if name in listed]
    return on_site or ([database] if database in names else names[:1])


def renamed_on_site(game, trade_dir):
    """(kind, English name) -> the Russian name the trade site has for an item, where that is no
    name of the game's: the site can take a new translation before the client prints it (Wings of
    Caelyn, 2026-12-30), and then knows the item by the new one alone. The two lists aren't aligned,
    so a new name is told by its group: the one name there the game doesn't know, for the one item
    whose name there the site doesn't know."""
    of_game = defaultdict(set)
    for (kind, _), (names, _) in game.items():
        of_game[kind].update(names)
    english, russian = defaultdict(set), defaultdict(set)
    for path, listed in (("items-en.json", english), ("items-ru.json", russian)):
        for group, entry in trade_entries(Path(trade_dir) / path):
            listed["gem" if group == "gem" else "item", group].add(entry["type"])
            if (entry.get("flags") or {}).get("unique"):
                listed["unique", group].add(entry["name"])
    renamed = {}
    for (kind, group), names in sorted(russian.items()):
        new = sorted(name for name in names - of_game[kind] if not name.startswith("Неогранённый камень "))
        gone = sorted(
            name for name in english[kind, group] if (kind, name) in game and names.isdisjoint(game[kind, name][0])
        )
        if len(new) == len(gone) == 1:
            renamed[kind, gone[0]] = new[0]
            print(f"{gone[0]} is {new[0]} on the Russian site, {game[kind, gone[0]][0][0]} in the game")
        elif new:
            print(f"the Russian site's names the game doesn't have, {kind} in {group}: {', '.join(new)}; for: {gone}")
    return renamed


def main(ee2_dir, repoe_dir, tables_dir, trade_dir):
    en = load_ndjson(Path(ee2_dir) / "en" / "items.ndjson")
    ru = load_ndjson(Path(ee2_dir) / "ru" / "items.ndjson")
    if len(en) != len(ru):
        sys.exit(f"{ee2_dir}: en has {len(en)} items, ru {len(ru)}: not the same database")
    game = game_items(tables_dir)
    bases = crafted_bases(ee2_dir, repoe_dir, trade_dir)
    overlay = unique_art()
    renamed = renamed_on_site(game, trade_dir)

    # Every item to write, once: (kind, English name) -> (the database's Russian name, its art).
    items = {}
    for e, r in zip(en, ru):
        if e.get("refName") != r.get("refName") or e.get("namespace") != r.get("namespace"):
            sys.exit(f"the files disagree at {e.get('refName')!r} / {r.get('refName')!r}")
        kind, icon = KINDS.get(e.get("namespace")), e.get("icon") or ""
        if kind and e.get("refName"):
            icon = "" if icon == "%NOT_FOUND%" else icon.removeprefix(ICON_PREFIX)
            items.setdefault((kind, e["refName"]), (r.get("name"), icon))
    database = len(items)
    listed_ru = set()
    for _, entry in trade_entries(Path(trade_dir) / "items-ru.json"):
        listed_ru |= {entry["type"], entry.get("name")}
    for group, entry in trade_entries(Path(trade_dir) / "items-en.json"):
        items.setdefault(("gem" if group == "gem" else "item", entry["type"]), (None, ""))
        if (entry.get("flags") or {}).get("unique"):
            items.setdefault(("unique", entry["name"]), (None, ""))
    for kind, name in game:
        if kind == "item" and name.startswith(("Runeforged ", "Runemastered ")):
            items.setdefault((kind, name), (None, ""))
    named = named_bases(Path(tables_dir) / "English")
    for row in exchange_items(Path(tables_dir) / "English"):
        items.setdefault(named[row][0], (None, ""))
    print(f"{database} items in the database, {len(items) - database} more")
    for name in overlay:
        items.setdefault(("unique", name), (None, ""))

    known_art = {art_file(icon): icon for _, icon in items.values() if icon}
    for _, entry in trade_entries(Path(trade_dir) / "static.json"):
        if entry.get("image"):
            icon = entry["image"].removeprefix("/gen/image/")
            known_art.setdefault(art_file(icon), icon)
    for icon in ITEM_ART.read_text(encoding="utf-8").splitlines():
        if icon and not icon.startswith("#"):
            known_art.setdefault(art_file(icon), icon)

    rows, crafted, unnamed = [], 0, []
    for (kind, name), (database_ru, icon) in items.items():
        names, arts = game.get((kind, name), ([], []))
        if kind == "unique" and name in overlay:
            russian, icon = overlay[name]
            if names and russian not in names:
                sys.exit(f"{UNIQUE_ART}: {name} is {russian}, in the game {names}")
            names = [russian]
        if not names:
            unnamed.append(name)
            continue
        if not icon or (arts and art_file(icon) not in arts and kind != "unique"):
            icon = next((known_art[art] for art in arts if art in known_art), icon)
        base_ids = bases.get(name, "") if kind == "item" else ""
        crafted += bool(base_ids)
        rows += [
            (kind, name, russian, icon, base_ids)
            for russian in [*russian_names(names, listed_ru, database_ru), renamed.get((kind, name))]
            if russian
        ]
    if unnamed:
        print(f"left out, no such name in the game: {', '.join(unnamed)}")
    print(f"without art: {sum(not row[3] for row in rows)}")
    drawn = unique_files(tables_dir)
    for kind, name, _, icons, _ in rows:
        files = {art_file(icon)[0] for icon in icons.split()}
        if kind == "unique" and files and name in drawn and not files & drawn[name]:
            print(f"{name} has {', '.join(files)}, in the game {', '.join(sorted(drawn[name]))}")
    for fields in rows:
        if any("\t" in field or "\n" in field for field in fields):
            sys.exit(f"a field of {fields[1]!r} holds a tab or newline")
    OUT.parent.mkdir(parents=True, exist_ok=True)
    lines = ["\t".join(fields) for fields in rows]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(rows)} items, {crafted} of them bases Craft of Exile crafts -> {OUT}")


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    main(*sys.argv[1:])
