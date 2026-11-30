"""Builds a GameTable game definition for Star Wars Destiny from cards.json.

Copy this script into the game's folder (next to cards.json) and run it there:

    python make_swdestiny_gamedef.py

It first downloads any card images it doesn't have yet (into one folder per set, e.g. AW/01001.jpg),
then writes gamedef.json next to itself. Re-running it is safe: images already downloaded are
skipped, and the old gamedef.json is kept as gamedef.json.bak.

Each die is coloured by its card's Color tag, using the game colours in GAME_COLORS (the game's
"Game Colors" in the editor, offered beside every colour field there).

Glyph images for die faces are optional: drop PNGs named after the glyph id into _glyphs/
(e.g. _glyphs/MD.png, _glyphs/Sh.png) and re-run; until then the faces show the glyph ids as text.

Only the Python standard library is used.
"""

import argparse
import html
import json
import re
import shutil
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

GAME_FOLDER = Path(__file__).resolve().parent
CARDS_JSON_PATH = GAME_FOLDER / "cards.json"
GAMEDEF_JSON_PATH = GAME_FOLDER / "gamedef.json"
GLYPHS_FOLDER = GAME_FOLDER / "_glyphs"

GAME_ID = "swdestiny"
GAME_NAME = "Star Wars Destiny"
DOWNLOAD_USER_AGENT = "GameTable gamedef generator"
DOWNLOAD_ATTEMPTS = 2
DOWNLOAD_TIMEOUT_SECONDS = 30

# Fixed ids so re-running the script gives the same file.
DRAW_DECK_ZONE_ID = "9a0d1f53-5c2e-4f43-9a62-2f8c1d0e6a01"
DISCARD_PILE_ZONE_ID = "9a0d1f53-5c2e-4f43-9a62-2f8c1d0e6a02"

# The die symbols cards.json uses, as GameTable glyphs: (glyph id, name).
SYMBOL_GLYPHS = [
    ("MD", "Melee Damage"),
    ("RD", "Ranged Damage"),
    ("ID", "Indirect Damage"),
    ("Sh", "Shield"),
    ("F", "Focus"),
    ("Dr", "Disrupt"),
    ("Dc", "Discard"),
    ("R", "Resource"),
    ("Re", "Reroll"),
    ("Sp", "Special"),
    ("*", "Any Symbol"),
]
RESOURCE_GLYPH_ID = "R"
# Card costs ("discard a card from your hand") have no symbol of their own in cards.json.
CARD_COST_GLYPH = ("Cd", "Card")

# A side as cards.json writes it: an optional +, an amount (digits or X), a symbol, then an
# optional cost: digits for resources, or i and digits for cards. A lone "-" is a blank side.
SIDE_PATTERN = re.compile(
    r"^(?P<modifier>\+)?(?P<amount>\d+|X)?(?P<symbol>MD|RD|ID|Sh|F|Dr|Dc|Re|R|Sp|\*)"
    r"(?:(?P<card_cost_marker>i)?(?P<cost>\d+))?$"
)
BLANK_SIDE = "-"
BLANK_FACE_TEXT = "0"

COLOR_NAMES_BY_FACTION_CODE = {"blue": "Blue", "red": "Red", "yellow": "Yellow", "gray": "Gray"}
# The game's named colours (gamedef.json "gameColors"), keyed by Color tag. A die takes the colour
# of its card's Color tag; a card whose colour isn't listed here leaves its die in the player's colour.
GAME_COLORS = [
    {"name": "Red", "colorHex": "#FF0000"},
    {"name": "Blue", "colorHex": "#0000FF"},
    {"name": "Yellow", "colorHex": "#FFFF00"},
    {"name": "Gray", "colorHex": "#888888"},
]

TAG_GROUP_TYPE = "Type"
TAG_GROUP_COLOR = "Color"
TAG_GROUP_AFFILIATION = "Affiliation"
TAG_GROUP_RARITY = "Rarity"
TAG_GROUP_SUBTYPE = "Subtype"
TAG_GROUP_PROPERTIES = "Properties"
TAG_GROUP_ORDER = [
    TAG_GROUP_TYPE,
    TAG_GROUP_COLOR,
    TAG_GROUP_AFFILIATION,
    TAG_GROUP_RARITY,
    TAG_GROUP_SUBTYPE,
    TAG_GROUP_PROPERTIES,
]
PROPERTY_UNIQUE = "Unique"
PROPERTY_HAS_DIE = "Has Die"
PROPERTY_HAS_ERRATA = "Has Errata"
PROPERTY_FLIP_CARD = "Flip Card"
PROPERTY_CAN_BE_ELITE = "Can Be Elite"


class GeneratorError(Exception):
    """Something in cards.json the script can't turn into a game definition."""


# ---------------------------------------------------------------------------
# Reading cards.json
# ---------------------------------------------------------------------------


def load_cards():
    if not CARDS_JSON_PATH.exists():
        raise GeneratorError(f"No cards.json next to the script ({CARDS_JSON_PATH})")
    with CARDS_JSON_PATH.open(encoding="utf-8") as cards_file:
        cards = json.load(cards_file)
    if not isinstance(cards, list):
        raise GeneratorError("cards.json should hold a list of cards")
    return cards


def image_file_name(card):
    """The card image's file name, e.g. 01001.jpg."""
    image_url = card.get("imagesrc") or ""
    return image_url.rsplit("/", 1)[-1] if image_url else None


def image_destination(card):
    file_name = image_file_name(card)
    return GAME_FOLDER / card["set_code"] / file_name if file_name else None


# ---------------------------------------------------------------------------
# Step 1: card images
# ---------------------------------------------------------------------------


def download_file(url, destination):
    """Downloads to a .part file first, so a stopped download never looks finished."""
    partial_destination = destination.with_name(destination.name + ".part")
    request = urllib.request.Request(url, headers={"User-Agent": DOWNLOAD_USER_AGENT})
    last_error = None
    for attempt in range(DOWNLOAD_ATTEMPTS):
        try:
            with urllib.request.urlopen(request, timeout=DOWNLOAD_TIMEOUT_SECONDS) as response:
                with partial_destination.open("wb") as partial_file:
                    shutil.copyfileobj(response, partial_file)
            partial_destination.replace(destination)
            return
        except (urllib.error.URLError, OSError) as error:
            last_error = error
            partial_destination.unlink(missing_ok=True)
            if attempt + 1 < DOWNLOAD_ATTEMPTS:
                time.sleep(2)
    raise last_error


def download_missing_card_images(cards):
    """Fetches each card's image unless it's already on disk. Returns the cards whose image
    couldn't be fetched, as (card code, reason)."""
    downloaded_path_by_url = {}
    failures = []
    total = len(cards)
    downloaded_count = 0
    for index, card in enumerate(cards, start=1):
        url = card.get("imagesrc")
        destination = image_destination(card)
        if not url or destination is None:
            failures.append((card["code"], "no image url"))
            continue
        if destination.exists() and destination.stat().st_size > 0:
            downloaded_path_by_url.setdefault(url, destination)
            continue
        destination.parent.mkdir(parents=True, exist_ok=True)
        already_downloaded = downloaded_path_by_url.get(url)
        if already_downloaded is not None and already_downloaded.exists():
            shutil.copyfile(already_downloaded, destination)
            continue
        print(f"[{index}/{total}] Downloading {card['set_code']}/{destination.name}")
        try:
            download_file(url, destination)
            downloaded_path_by_url[url] = destination
            downloaded_count += 1
        except Exception as error:  # noqa: BLE001 - one bad image shouldn't stop the rest
            failures.append((card["code"], str(error)))
            print(f"    failed: {error}")
    print(f"Images: {downloaded_count} downloaded, {len(failures)} failed, the rest already present")
    return failures


# ---------------------------------------------------------------------------
# Step 2: glyphs
# ---------------------------------------------------------------------------


def glyph_image_file_name(glyph_id):
    """_glyphs/<id>.png, or None when it isn't there. '*' can't be in a Windows file name, so the
    Any Symbol glyph's image is any.png."""
    file_name = "any.png" if glyph_id == "*" else f"{glyph_id}.png"
    return file_name if (GLYPHS_FOLDER / file_name).exists() else None


def build_glyphs():
    glyphs = []
    for glyph_id, name in SYMBOL_GLYPHS + [CARD_COST_GLYPH]:
        glyph = {"glyphId": glyph_id, "name": name}
        image_file = glyph_image_file_name(glyph_id)
        if image_file:
            glyph["imagePath"] = image_file
        glyphs.append(glyph)
    return glyphs


# ---------------------------------------------------------------------------
# Step 3 + 4: dice
# ---------------------------------------------------------------------------


def convert_side_to_face_text(side, card_code):
    """One cards.json side as GameTable face text: '2RD1' -> '2RD ^1R', '2MDi1' -> '2MD ^1Cd',
    'XRD' -> 'XRD', '-' -> '0'."""
    if side == BLANK_SIDE:
        return BLANK_FACE_TEXT
    match = SIDE_PATTERN.match(side)
    if not match:
        raise GeneratorError(f"Card {card_code}: can't read the die side {side!r}")
    face_text = (match["modifier"] or "") + (match["amount"] or "") + match["symbol"]
    if match["cost"]:
        cost_glyph_id = CARD_COST_GLYPH[0] if match["card_cost_marker"] else RESOURCE_GLYPH_ID
        face_text += f" ^{match['cost']}{cost_glyph_id}"
    return face_text


def face_text_problem(face_text, known_glyph_ids):
    """Mirrors GameTable's face parser (custom_dice.rs) closely enough to catch mistakes here
    instead of in the app. None when the face reads fine."""
    if face_text == BLANK_FACE_TEXT:
        return None
    has_shown_entry = False
    for entry in face_text.split():
        is_cost = entry.startswith("^")
        entry_without_marker = entry[1:] if is_cost else entry
        entry_match = re.match(r"^([+-])?(\d+)?(.*)$", entry_without_marker)
        sign, digits, rest = entry_match.groups()
        has_amount = bool(digits)
        glyph_id = rest
        if not digits and rest not in known_glyph_ids and rest.startswith("X") and rest[1:] in known_glyph_ids:
            has_amount, glyph_id = True, rest[1:]
        if glyph_id not in known_glyph_ids:
            return f"unknown glyph {glyph_id!r} in {entry!r}"
        if (sign or is_cost) and not has_amount:
            return f"{entry!r} needs an amount"
        has_shown_entry = has_shown_entry or not is_cost
    return None if has_shown_entry else "a face can't be only a cost"


def card_color_name(card):
    """The card's Color tag."""
    return COLOR_NAMES_BY_FACTION_CODE.get(card["faction_code"], card["faction_name"])


def die_color_hex(card):
    """The game colour matching the card's Color tag, or None (the die then takes the player's colour)."""
    color_name = card_color_name(card)
    return next((color["colorHex"] for color in GAME_COLORS if color["name"] == color_name), None)


def card_title(card):
    subtitle = clean_text(card.get("subtitle"))
    return f"{card['name']}, {subtitle}" if subtitle else card["name"]


def build_dice(cards, known_glyph_ids):
    """One die per card with sides, id = the card's code. A reprint whose faces match the card it
    reprints shares that card's die. Each die is coloured by its card's Color tag. Returns (dice, die
    id by card code)."""
    dice = []
    die_id_by_card_code = {}
    die_faces_by_card_code = {}
    for card in cards:
        sides = card.get("sides")
        if not sides:
            continue
        face_texts = [convert_side_to_face_text(side, card["code"]) for side in sides]
        for face_text in face_texts:
            problem = face_text_problem(face_text, known_glyph_ids)
            if problem:
                raise GeneratorError(f"Card {card['code']}: die face {face_text!r}: {problem}")
        faces = ", ".join(face_texts)
        die_faces_by_card_code[card["code"]] = faces

        original_code = card.get("reprint_of")
        if original_code and die_faces_by_card_code.get(original_code) == faces:
            die_id_by_card_code[card["code"]] = die_id_by_card_code[original_code]
            continue
        die = {"id": card["code"], "name": card_title(card), "sides": len(face_texts), "faces": faces}
        color_hex = die_color_hex(card)
        if color_hex:
            die["colorHex"] = color_hex
        dice.append(die)
        die_id_by_card_code[card["code"]] = card["code"]
    return dice, die_id_by_card_code


# ---------------------------------------------------------------------------
# Step 5: cards
# ---------------------------------------------------------------------------


def clean_text(value):
    """Card text without HTML markup: list items become lines, tags are dropped, entities are
    decoded, and [special]-style symbol markers are kept. None when nothing is left."""
    if value is None:
        return None
    text = str(value)
    text = re.sub(r"<br\s*/?>", "\n", text, flags=re.IGNORECASE)
    text = re.sub(r"<li>", "\n- ", text, flags=re.IGNORECASE)
    text = re.sub(r"<[^>]+>", "", text)
    text = html.unescape(text).replace("\xa0", " ")
    text = "\n".join(line.rstrip() for line in text.splitlines()).strip()
    return text or None


def is_elite_capable(card):
    """Points written as 'regular/elite', e.g. '12/15'."""
    return "/" in (card.get("points") or "")


def card_tags(card):
    """(group, tag) pairs for the card."""
    tags = [
        (TAG_GROUP_TYPE, card["type_name"]),
        (TAG_GROUP_COLOR, card_color_name(card)),
        (TAG_GROUP_AFFILIATION, card["affiliation_name"]),
        (TAG_GROUP_RARITY, card["rarity_name"]),
    ]
    for subtype in card.get("subtypes") or []:
        tags.append((TAG_GROUP_SUBTYPE, subtype["name"]))
    property_flags = [
        (PROPERTY_UNIQUE, card.get("is_unique")),
        (PROPERTY_HAS_DIE, card.get("has_die")),
        (PROPERTY_HAS_ERRATA, card.get("has_errata")),
        (PROPERTY_FLIP_CARD, card.get("flip_card")),
        (PROPERTY_CAN_BE_ELITE, is_elite_capable(card)),
    ]
    tags.extend((TAG_GROUP_PROPERTIES, name) for name, is_set in property_flags if is_set)
    return [(group, tag) for group, tag in tags if tag]


def card_extra_fields(card):
    """Free-form fields, only those with a value."""
    def joined_codes(value):
        return ", ".join(value) if isinstance(value, list) else value

    fields = {
        "Subtitle": clean_text(card.get("subtitle")),
        "Cost": card.get("cost"),
        "Health": card.get("health"),
        "Points": card.get("points"),
        "Deck Limit": card.get("deck_limit"),
        "Text": clean_text(card.get("text")),
        "Flavor": clean_text(card.get("flavor")),
        "Illustrator": clean_text(card.get("illustrator")),
        "Card Number": card.get("position"),
        "Reprint Of": card.get("reprint_of"),
        "Reprints": joined_codes(card.get("reprints")),
        "Parallel Die": card.get("parallel_die"),
    }
    return {name: str(value) for name, value in fields.items() if value is not None and str(value) != ""}


def build_card(card, die_id_by_card_code):
    definition = {"id": card["code"], "cardTitle": card_title(card)}
    file_name = image_file_name(card)
    if file_name:
        definition["imagePath"] = file_name
    extra_fields = card_extra_fields(card)
    if extra_fields:
        definition["extraFields"] = extra_fields
    definition["types"] = [f"{group}|{tag}" for group, tag in card_tags(card)]
    die_id = die_id_by_card_code.get(card["code"])
    if die_id:
        # An elite character comes with two of its die.
        definition["dice"] = [die_id, die_id] if is_elite_capable(card) else [die_id]
    return definition


def build_sets(cards, die_id_by_card_code):
    """Sets in the order they first appear, each holding its cards."""
    sets_by_code = {}
    for card in cards:
        game_set = sets_by_code.setdefault(
            card["set_code"], {"id": card["set_code"], "name": card["set_name"], "cards": []}
        )
        game_set["cards"].append(build_card(card, die_id_by_card_code))
    return list(sets_by_code.values())


def build_tag_groups(cards):
    tags_by_group = {group: set() for group in TAG_GROUP_ORDER}
    for card in cards:
        for group, tag in card_tags(card):
            tags_by_group[group].add(tag)
    return [
        {"id": group.lower(), "name": group, "tags": sorted(tags_by_group[group])}
        for group in TAG_GROUP_ORDER
        if tags_by_group[group]
    ]


# ---------------------------------------------------------------------------
# Step 6 + 7: the game definition
# ---------------------------------------------------------------------------


def find_card_back_image():
    """A cardback.* image in the game folder, if the user has added one."""
    for candidate in sorted(GAME_FOLDER.glob("cardback.*")):
        if candidate.suffix.lower() in (".png", ".jpg", ".jpeg", ".webp"):
            return candidate.name
    return None


def build_game_definition(cards):
    glyphs = build_glyphs()
    known_glyph_ids = {glyph["glyphId"] for glyph in glyphs}
    dice, die_id_by_card_code = build_dice(cards, known_glyph_ids)
    game_definition = {
        "id": GAME_ID,
        "name": GAME_NAME,
        "sets": build_sets(cards, die_id_by_card_code),
    }
    card_back_image = find_card_back_image()
    if card_back_image:
        game_definition["cardBacks"] = [{"id": "default", "name": "Default", "imagePath": card_back_image}]
    game_definition["zones"] = [
        {"id": DRAW_DECK_ZONE_ID, "name": "Draw Deck", "dealsBuiltDeck": True, "autoShuffle": True},
        {
            "id": DISCARD_PILE_ZONE_ID,
            "name": "Discard Pile",
            "faceUp": True,
            "shuffleable": False,
            "visibleToAll": True,
            "isDiscardPile": True,
        },
    ]
    game_definition["tagGroups"] = build_tag_groups(cards)
    game_definition["gameColors"] = GAME_COLORS
    game_definition["usesCustomDice"] = True
    game_definition["customGlyphs"] = glyphs
    game_definition["customDice"] = dice
    return game_definition


def write_gamedef_json(game_definition):
    if GAMEDEF_JSON_PATH.exists():
        shutil.copyfile(GAMEDEF_JSON_PATH, GAMEDEF_JSON_PATH.with_name("gamedef.json.bak"))
    with GAMEDEF_JSON_PATH.open("w", encoding="utf-8", newline="\n") as gamedef_file:
        json.dump(game_definition, gamedef_file, ensure_ascii=False, indent=2)
        gamedef_file.write("\n")


def print_summary(game_definition, download_failures):
    card_count = sum(len(game_set["cards"]) for game_set in game_definition["sets"])
    cards_with_dice = sum(1 for game_set in game_definition["sets"] for card in game_set["cards"] if "dice" in card)
    print(f"Wrote {GAMEDEF_JSON_PATH}")
    print(f"  {card_count} cards in {len(game_definition['sets'])} sets")
    print(f"  {len(game_definition['customDice'])} dice ({cards_with_dice} cards come with dice)")
    uncolored_dice = sum(1 for die in game_definition["customDice"] if "colorHex" not in die)
    if uncolored_dice:
        print(f"  {uncolored_dice} dice have no game color for their card's Color tag (they use the player's color)")
    print(f"  {len(game_definition['tagGroups'])} tag groups, {len(game_definition['customGlyphs'])} glyphs")
    if "cardBacks" not in game_definition:
        print("  No card back yet: add cardback.png (or .jpg/.webp) here and re-run.")
    if download_failures:
        print(f"  {len(download_failures)} images couldn't be downloaded (re-run to retry):")
        for card_code, reason in download_failures[:20]:
            print(f"    {card_code}: {reason}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--no-download", action="store_true", help="skip downloading card images (for testing)")
    arguments = parser.parse_args()
    try:
        cards = load_cards()
        download_failures = [] if arguments.no_download else download_missing_card_images(cards)
        game_definition = build_game_definition(cards)
        write_gamedef_json(game_definition)
        print_summary(game_definition, download_failures)
    except GeneratorError as error:
        print(f"Error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
