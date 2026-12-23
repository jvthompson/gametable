# GameTable game format

A game is a folder (or a `.gamedef` package, which is that folder zipped). This describes **format 2**,
written by GameTable since the game-format rework. Format 1 (one big `gamedef.json`) is still read, and a
game in it is converted the first time the Game Definition Editor saves it.

## Layout

```text
<game id>/
  gamedef.json                  the manifest (below)
  gamedef.v1.json.bak           the old single-file gamedef.json, kept when a format 1 game is converted
  <setId>/cards.json            the cards of one set
  <setId>/<card art>            the art of that set (jpg, png, webp)
  cards.json                    the cards of a game that has no sets (empty lists stay in the manifest)
  _scenarios/<scenarioId>.json  one scenario each
  _decks/  _tokens/  _documents/  ...  as before
```

A set folder is self-contained: drop one in, replace it, or delete it, and the manifest is the only other
thing to touch. Set and scenario ids that are not valid file names (`/ \ : * ? " < > |`, leading or trailing
dots) are written with `_` in their place; the manifest's `file` says where each one is.

## `gamedef.json` (the manifest)

The same fields as format 1 (`id`, `name`, `zones`, `tagGroups`, `fieldSchema`, `cardBacks`, `gameBoards`,
`tokens`, `customDice`, ...), with these differences:

| field | format 1 | format 2 |
|---|---|---|
| `formatVersion` | absent | `2`, first in the file |
| `sets[]` | `{id, name, packSettings, cards: [...]}` | `{id, name, packSettings, cardCount, file}`; `file` is `<setId>/cards.json` |
| `cards` (game without sets) | the list | `"cardsFile": "cards.json"`, or an empty `"cards": []` inline |
| `scenarios[]` | the whole scenarios | `{id, name, file}`; `file` is `_scenarios/<id>.json` |

`cardCount` is for people and tools reading the manifest; the file's own list is the truth.

## `<setId>/cards.json`

```json
{ "cards": [ { "id": "hack_001", "cardTitle": "...", "imagePath": "hack_001.webp", "types": ["Rarity|Rare"],
               "extraFields": { "cost": "3" } } ] }
```

Cards are written as in format 1 without `setId` (the file's set is the set). Image paths stay bare file
names, relative to the set's folder.

### Tag ids

Each tag of a tag group has an id, listed in the manifest beside the group's `tags` (same order):

```json
"tagGroups": [ { "id": "7c0e...", "name": "Rarity", "tags": ["Common", "Rare"], "tagIds": [1, 2] } ]
```

A card's `types` lists its tags as those ids: `"types": [2, 7]` instead of `["Rarity|Rare", "Type|Hero"]`. An
entry that is not a tag of any group (a bare legacy name, or text naming a tag that was deleted) stays text, so
`"types": [2, "Plain"]` is valid. Ids are whole numbers, unique in the game; a tag in two groups has two ids.

What this buys: renaming a tag group, or reordering its tags, changes only `gamedef.json`; no card file is
rewritten. When a game is saved, each tag keeps the id it had in the manifest on disk (matched by the group's
`id` and the tag's name); a new tag gets a number nobody has used. A card that has a number no group lists makes the game fail to
load, with the card file named, rather than losing the tag silently.

### Typed values

A card's `extraFields` hold text in memory (and in format 1). When the manifest's `fieldSchema` declares a
field as a whole number, a decimal, or a yes/no (`flag`), its value is written as a JSON number or
`true`/`false` **only if reading it back gives exactly the same text**:

| declared as | text | written as | stays text |
|---|---|---|---|
| integer | `"3"`, `"-12"` | `3`, `-12` | `"007"`, `" 4"`, `"12/15"`, `"+3"` |
| decimal | `"1.5"`, `"2"` | `1.5`, `2` | `"3.0"`, `"1e3"`, `".5"` |
| flag | `"true"`, `"false"` | `true`, `false` | `"yes"`, `"no"`, `"True"` |

Keys that are not declared, and text fields, are never converted. Readers turn a number or flag in a
declared field back into text (a whole number without a decimal point, `true`/`false`); a number in an
undeclared field is left as written.

## `_scenarios/<id>.json`

One scenario, exactly as it was written inside the single file (`id`, `name`, `zones`, `placements`, ...).

## Rules for readers

- A `gamedef.json` without `formatVersion` is format 1: read it as a single document.
- A `formatVersion` newer than the reader knows is refused; do not guess.
- A `file` path must stay inside the game folder: relative, `/` separators, no `..`, no drive or leading `/`.
- Reassembling a game (manifest plus the files it lists) gives exactly the format 1 document; both the
  network protocol (`gameData`) and the editor's autosave drafts still carry that single document.

## Writing (what the editor does)

1. Cut the game into files (`gametable_core::game_format::split_game`).
2. Write each set and scenario file only if its bytes changed, through a temporary file renamed into place.
3. Write the manifest last, so an interrupted save leaves the old manifest pointing at files that exist.
4. Remove files the previous manifest listed that the new one does not (an emptied folder goes with its file;
   art and anything else is never touched).
5. If the folder held a format 1 file, copy it to `gamedef.v1.json.bak` first, unless a backup is already there.

`cargo run -p gametable --example gamedef_convert -- <game folder>` does the conversion from the command line.

## Server and sync

The server lists every `.json` of the game in its download manifest, so clients fetch the set and scenario
files like any other asset, and its manifest hash changes when any of them does. The protocol version
went from 7 to 8 with this format: an older build refuses to join with a message instead of misreading a
format 2 game.

## Not in format 2 yet

A `faces` list for two-sided cards, deck rules in the manifest, and loading set or scenario files only when opened. See
the Stage 4 notes in `PORT_PLAN.md`.
