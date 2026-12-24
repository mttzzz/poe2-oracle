#!/usr/bin/env python3
"""Builds crates/poe2-oracle/assets/data/rune-recipes.tsv: what the app reads the game's
Runeshape Combinations book by (`crates/poe2-oracle/src/rune_book.rs`) -- the drawing of every
rune, a piece of the page that is on the screen whenever the book is open, and every combination
with its reward. All of it is the game's own, read from the patch CDN with pathofexile-dat
(https://github.com/SnosMe/poe-dat-viewer):

- its tables Expedition2Recipes, Expedition2Runes, BaseItemTypes and ItemClasses
  (`game-tables.json`);
- its art: the book's page and each rune as the book draws it (`rune-art.json`; pathofexile-dat
  cuts the art with ImageMagick).

Everything is drawn at the scale the app compares at: that of a game 810 pixels high, where the
4K art is 3/8 of its size and a rune's drawing is 24 pixels wide. A picture is written as hex, a
byte per pixel, rows top to bottom.

Rows, tab-separated, by their first field:
- `page`: where the piece of the page is on the screen (x, y), its width and height, and its
  brightness;
- `rune`: the rune's id, its brightness and its warmth (red less blue, halved, 128 for none) on a
  tile of the book;
- `recipe`: the runes' ids in order, comma-separated; how many of the reward it gives; the
  reward's metadata id, empty when it isn't one item (a random unique); its English name; the
  lowest and highest area level it's offered at; and for a cut skill gem, which the Currency
  Exchange doesn't trade, its level, 0 when the game names none -- empty for anything else.

Usage (from the repo root; needs Pillow):
    python3 packaging/data/generate_rune_recipes.py <game tables folder> <rune art folder>
"""

import json
import re
import sys
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parents[2] / "crates/poe2-oracle/assets/data/rune-recipes.tsv"

# The book's page, whose top left corner the game draws at the screen's: 4K art, a pixel a pixel.
PAGE_ART = "Art/2DArt/UIImages/InGame/Expedition/Tome/4K/RecipeTomePage1"
PAGE_SCALE = 3 / 8
# The piece of it: the ornament left of the title, below where a tab of the book of all known
# combinations hangs over the page.
PIECE = (40, 84, 70, 18)
RUNE_SIZE = 24
# A tile's paper, as the book draws it on the test machine (2026-12-24): the runes' art is
# transparent around the strokes.
TILE = (196, 182, 152)
# The rune the game fills ten slots of a test recipe with; the book never shows it.
UNUSED_RUNE = "Bait"
# `[Rarity|Unique] Boots` reads `Unique Boots`.
# The item classes of cut gems.
GEM_CLASSES = {"Active Skill Gem", "Support Skill Gem", "Meta Skill Gem"}
MARKUP = re.compile(r"\[(?:[^\]|]*\|)?([^\]|]*)\]")


def load_json(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def art(folder, name):
    return Image.open(Path(folder) / (name.replace("/", "@") + ".png")).convert("RGBA")


def pixels(image):
    """An image's (red, green, blue) triples, rows top to bottom."""
    data = image.convert("RGB").tobytes()
    return list(zip(data[0::3], data[1::3], data[2::3], strict=True))


def brightness(pixel):
    red, green, blue = pixel
    return round(0.299 * red + 0.587 * green + 0.114 * blue)


def hex_of(values):
    return bytes(values).hex()


def page_row(art_folder):
    page = art(art_folder, PAGE_ART).convert("RGB")
    size = [round(side * PAGE_SCALE) for side in page.size]
    x, y, width, height = PIECE
    piece = page.resize(size, Image.BOX).crop((x, y, x + width, y + height))
    return ["page", *map(str, PIECE), hex_of(map(brightness, pixels(piece)))]


def rune_row(rune, art_folder):
    drawing = art(art_folder, rune["TomeArt"])
    tile = Image.new("RGBA", drawing.size, (*TILE, 255))
    tile.alpha_composite(drawing)
    scaled = pixels(tile.convert("RGB").resize((RUNE_SIZE, RUNE_SIZE), Image.LANCZOS))
    warmth = (min(255, max(0, round(128 + (red - blue) / 2))) for red, _, blue in scaled)
    return ["rune", rune["Id"], hex_of(map(brightness, scaled)), hex_of(warmth)]


def recipe_row(recipe, runes, bases, classes):
    ids = [runes[index]["Id"] for index in recipe["Runes"]]
    base = None if recipe["Reward"] is None else bases[recipe["Reward"]]
    name = MARKUP.sub(r"\1", recipe["Description"]) or (base and base["Name"])
    gem = base is not None and classes[base["ItemClass"]]["Id"] in GEM_CLASSES
    if not name:
        sys.exit(f"recipe {recipe['Id']} has neither a description nor a reward")
    return [
        "recipe",
        ",".join(ids),
        str(recipe["RewardCount"]),
        base["Id"] if base else "",
        name,
        str(recipe["MinLevelReq"]),
        str(recipe["MaxLevelReq"]),
        str(recipe["RewardGemLevel"]) if gem else "",
    ]


def main(tables_folder, art_folder):
    tables = Path(tables_folder) / "English"
    runes = load_json(tables / "Expedition2Runes.json")
    bases = load_json(tables / "BaseItemTypes.json")
    classes = load_json(tables / "ItemClasses.json")
    recipes = [
        recipe_row(recipe, runes, bases, classes)
        for recipe in load_json(tables / "Expedition2Recipes.json")
    ]
    recipes = sorted(recipe for recipe in recipes if UNUSED_RUNE not in recipe[1].split(","))
    drawn = [rune for rune in runes if rune["Id"] != UNUSED_RUNE]
    rows = [page_row(art_folder), *(rune_row(rune, art_folder) for rune in drawn), *recipes]
    for row in rows:
        if any("\t" in field or "\n" in field for field in row):
            sys.exit(f"a field of {row[1]!r} holds a tab or newline")
    OUT.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8", newline="\n")
    print(f"{len(drawn)} runes, {len(recipes)} recipes -> {OUT}")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
