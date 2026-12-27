#!/usr/bin/env python3
"""Builds crates/trade-client/data/cx-items.tsv: every item the in-game Currency Exchange takes, with the trade site's id of
it and its names in both client languages, from the game's own tables on the patch CDN (game-tables.json) and the
trade site's list of exchange items (`GET https://www.pathofexile.com/api/trade2/data/static`, the English site).

GGG's public exchange history (https://web.poecdn.com/api/currency-exchange/poe2/<hour>) names an item by its base
item's metadata id (`Metadata/Items/Currency/CurrencyModValues`); the trade site, its listings and the app's market
by the static list's id (`divine`). The two meet at the item's English name: a base's `Name` is the static entry's
`text`. On 2026-09-23 that gave every static entry an id, and it agreed with all 734 metadata-to-id pairs poe2scout
lists. Quest copies of an item (item class `QuestItem`) share its name but never trade and are left out; the other
bases sharing a name, such as a legacy pinnacle key beside the current one, all get the entry's id.

What the exchange takes is the game's to say (its CurrencyExchange table): the site's list leaves some of it out.
Since 1.0 its lineage support gem group is empty while the exchange trades 88 of them, and it lacks a soul core and
three fluxes (2026-12-27). Such an item keeps the id and the group it has in the table now; a new one gets the id the
site makes of a name (`Hyrri's Draw`: `hyrris-draw`) and the group of the items beside it on the exchange.

A row: the metadata id, the trade id, the static list's group id (`Currency`, `Ritual`, ...), the English and the
Russian name, tab-separated, sorted by metadata id.

Usage (from the repo root, inside the lane):
    python3 packaging/data/generate_cx_ids.py <game tables folder> <static.json> [<exchange hour.json>]

Given a saved exchange hour, it also lists the metadata ids the hour trades that the table lacks.
"""

import json
import re
import sys
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path

OUT = Path(__file__).resolve().parents[2] / "crates/trade-client/data/cx-items.tsv"


def load_json(path):
    with open(path, encoding="utf-8") as file:
        return json.load(file)


def exchange_items(english):
    """The items the game's exchange takes in some league: each base's row in BaseItemTypes, by the item's place among
    the exchange's own tabs. `english` is the game tables' English folder."""
    return {
        row["Item"]: (row["Category"], row["SubCategory"])
        for row in load_json(english / "CurrencyExchange.json")
        if row["EnabledInStandardLeague"] or row["EnabledInChallengeLeague"]
    }


def site_id(name):
    """The id the trade site makes of an item's English name."""
    plain = "".join(c for c in unicodedata.normalize("NFD", name) if not unicodedata.combining(c))
    return re.sub(r"[^a-z0-9]+", "-", plain.lower().replace("'", "")).strip("-")


def main(tables_folder, static_path, hour_path=None):
    english, russian = Path(tables_folder) / "English", Path(tables_folder) / "Russian"
    classes = [row["Id"] for row in load_json(english / "ItemClasses.json")]
    bases = load_json(english / "BaseItemTypes.json")
    russian_names = {row["Id"]: row["Name"] for row in load_json(russian / "BaseItemTypes.json")}
    exchange = {bases[row]["Id"]: place for row, place in exchange_items(english).items()}
    now = {
        row[0]: (row[1], row[2])
        for row in (line.split("\t") for line in OUT.read_text(encoding="utf-8").splitlines())
    }

    listed = {}
    for group in load_json(static_path)["result"]:
        for entry in group["entries"]:
            # The site's list separators, not items.
            if entry["id"] == "sep":
                continue
            if entry["text"] in listed:
                sys.exit(f"two static entries are named {entry['text']!r}")
            listed[entry["text"]] = (entry["id"], group["id"])

    rows, unlisted = [], []
    beside = defaultdict(Counter)
    for base in bases:
        known = listed.get(base["Name"])
        if known and classes[base["ItemClass"]] != "QuestItem":
            rows.append((base["Id"], *known))
        elif base["Id"] in exchange:
            known = now.get(base["Id"])
            unlisted.append((base["Id"], base["Name"], known))
        if known and base["Id"] in exchange:
            beside[exchange[base["Id"]]][known[1]] += 1
    new = []
    for metadata_id, name, known in unlisted:
        if not known:
            groups = beside[exchange[metadata_id]].most_common(1)
            if not groups:
                sys.exit(f"{name}: no item beside it on the exchange says its group")
            known = (site_id(name), groups[0][0])
            new.append(f"{name} ({known[0]}, {known[1]})")
        rows.append((metadata_id, *known))

    english_names = {base["Id"]: base["Name"] for base in bases}
    rows = sorted((*row, english_names[row[0]], russian_names[row[0]]) for row in rows)
    named = {}
    for _, trade_id, _, *names in rows:
        if "" in (trade_id, *names) or any("\t" in name or "\n" in name for name in names):
            sys.exit(f"{trade_id!r}: a name is empty or holds a tab or newline")
        for language, name in enumerate(names):
            if named.setdefault((language, name), trade_id) != trade_id:
                sys.exit(f"{name!r} names both {trade_id} and {named[language, name]}")
    OUT.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8", newline="\n")
    ids = {row[1] for row in rows}
    print(f"{len(rows)} metadata ids, {len(ids)} trade ids -> {OUT}")
    print(f"the site's list lacks {len(unlisted)} the exchange takes; new to the table: {', '.join(new) or 'none'}")
    unnamed = sorted(text for text, (trade_id, _) in listed.items() if trade_id not in ids)
    if unnamed:
        print(f"static entries no base is named: {', '.join(unnamed)}")

    if hour_path:
        traded = {
            metadata_id
            for market in load_json(hour_path)["markets"]
            for metadata_id in market["market_pair"]
        }
        lacking = sorted(traded - {row[0] for row in rows})
        print(f"the hour trades {len(traded)} items; not in the table: {', '.join(lacking) or 'none'}")


if __name__ == "__main__":
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    main(*sys.argv[1:])
