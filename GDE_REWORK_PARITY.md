# GDE rework: feature parity checklist

Every feature of the Game Definition Editor as it was on `main` (e89e4b3). The rework (branch `gde_rework`) must keep all of
it. Tick an item once it works in the new UI. `[x]` done · `[~]` kept as before, not yet re-laid-out · `[ ]` not yet checked.
Plan: `C:\Users\jvtho\.claude\plans\nifty-doodling-candy.md`.

Items marked (NEW) are additions from the rework scope, not parity.

## Shell
- [x] Game name in the header; unsaved-changes prompt on Back, Quit, New, Open (Discard Changes / Cancel)
- [x] New Game Definition (id prompt, validation, "already exists"), Open Existing (.json picker, "not a valid game definition")
- [x] Rulebook overlay (Ctrl+R; while open nothing else gets keys)
- [x] Tools: Check for Duplicate Card IDs, Merge Duplicate Card Images (now in the File menu)
- [x] Save (Cards Without a Set warning with Save Anyway), toast "Saved to ..." / "Could not save"
- [x] Save to Zip (saves first, waits out the warning, replace confirm, progress with Cancel, finish dialog)
- [x] Header note "plays from X.gamedef; Save to Zip to update it"
- [x] Optional pages: Tokens, Custom Dice, Scenarios (shown in the rail; dimmed with an Off tag until turned on) (NEW: no longer vanish)
- [x] Back-to-Cards fallback no longer needed: a page for a switched-off feature shows a "Turn on" prompt (NEW)
- [x] Development hook `GAMETABLE_GAMEDEF_TAB` keeps working (rail ids, old tab labels, `boards`/`playmats`)
- [x] (NEW) Left navigation rail, collapsible to icons (auto at < 1100 px)
- [x] (NEW) Undo / Redo for gamedef.json data: header buttons, Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z
- [x] (NEW) Ctrl+S saves
- [ ] (NEW) Convert to WebP / Shrink / imports labelled "can't be undone"; confirmation only for those
- [ ] (NEW) Delete shows an Undo toast; "used by" text
- [x] (NEW) Problems page (rail badge with a count; duplicate zone ids, orphaned board and scenario placements, missing cards in scenarios, bad glyph ids, dice faces that don't read, cards in no set, duplicate card ids, missing card backs or dice, unnamed or duplicate tokens, card backs without an image; each has a button to the fixing page). Missing image files are not checked yet
- [x] (NEW) Safe renames for zone and card ids (not glyph ids yet)
- [x] (NEW) Round-trip test: real folder games save back byte-identical
- [x] (NEW) Progress tray replaces the four modal progress dialogs (editing continues while a job runs)
- [x] (NEW) Ctrl+K jump to pages and actions; last page and rail choice remembered per game
- [x] (NEW) Autosave recovery, remembered split and pane widths, jump to items, text-size-aware headers, shortcuts sheet
- [x] (NEW) Cards: duplicate, bulk delete, Ctrl+A, extra-field key autocomplete, numeric extras stay numbers
- [x] (NEW) Problems: missing image files (on demand); safe renames now include glyph ids; delete toasts say what used the item
- [ ] (NEW) Bulk image import into a set; per-face die errors; placement inspector

## General (Overview, Colors, Card Backs, Tags)
Split into four rail pages, drawn as form cards (Overview and Colors in two columns when wide; Card Backs has a visible
Make default; Tags is a groups list plus a tags pane).
- [~] Game name field
- [~] Toggles: Contains Scenarios, Uses Tokens, Uses Custom Dice, Same Table Orientation For Everyone (with explanations)
- [~] Card backs: add (image picker, name from file), replace image, clear image, rename, orientation (portrait/left/right), delete, reorder, first = default, Scenario Card Back dropdown (only when a card is a scenario card)
- [~] Game colors: add, edit colour (#RRGGBB), rename, delete, reorder
- [~] Table colors: Tabletop and Current Turn, default preview, clear
- [~] Tag groups: add (no empty/duplicate), rename (cascades to cards), delete, reorder, collapse; tags: add (duplicate error), remove, drag-reorder

## Boards
- [x] Add board (image from `_playmats`), reorder, select, delete (Undo toast), replace image, Kind (Player/Shared), Scale (10-200%) — now in a right-hand inspector; (NEW) duplicate board, search, row menu, 'on table' badge
- [x] Board Preview (toolbar: Add zone..., Copy Zones, Paste Zones; right-click still works): reference card, centre marker, zone add (right-click, list picker), drag, drag off board to remove, x button, Set Scale (widget zones, 25-400%), not-fitting and deleted zone warnings, scenario zones on shared boards
- [x] Copy Zones / Paste Zones (with outcome toasts)
- [x] Table Preview (toolbar: Add to table...; inspector: Put on table, Turn 90, Take off, Can be toggled, Locked to centre; right-click menus unchanged): players 1-6, zoom/pan (wheel, drag, middle button, fit), add to table, add for player N, place separately, belongs to (give), turn 90 degrees, can be toggled (F12), locked to centre, take off table, dimmed other-seat copies, seat labels, badges, empty-state messages, selection sync with the list

## Zones
- [x] Add, delete (Undo toast), reorder, select, badges, Card/Widget kind; (NEW) duplicate, search, row menu, draggable divider
- [x] Card zone (as cards: Zone, Ownership, Behavior, Dealing or Shared deck, Starting contents): name, id, Shared, Visible To All, Face Up, Shuffleable, Auto Shuffle, Is Discard Pile, Flippable, Orientation, Deals Built Deck (+ Deck Type, Deck Optional), Temporary, Standard 52 Deck, Deck Name, Side, starting contents (card dropdown, quantity stepper, add/remove, "ignored while" notes)
- [x] Widget zone: Shared, Widget Type, Side, Counter (image, starting value/colour/text colour), Token Bag (image, Returnable, token entries with quantity)

## Sets
- [x] Add Set from a folder (shrink / WebP options, background job with progress and Cancel, duplicate-id toast), reorder, select
- [x] Set name, read-only id and count, Pack Settings per rarity (0 removes; now always shown, with a note when the game has no rarities or the set's cards carry none), delete removes the set's cards (not files) with an Undo toast instead of a confirmation (NEW: search, row menu, draggable divider)

## Cards
- [x] Add Card (single-set auto-assignment); Batch tools menu: Suggest Titles, Shrink Card Art, Convert to WebP (both say they change files and can't be undone; apply, immediate save, delete originals)
- [~] Filters (set, tag groups include/exclude, sort, clear), search (`:field` syntax, autocomplete), card-size slider
- [~] Pool selection: click, Shift range, Ctrl toggle; Tab / Shift+Tab card navigation
- [~] Resizable pool / preview / form columns
- [x] Preview: front and back, size label, previous/next with position; the two Tab options moved to the form's ⋮ options menu
- [x] Single form: title, Suggest Title, delete (Undo toast, image file kept), orientation, set, image (choose, clear, rotate left/right), card back (default / game backs / Unique with its rotate and orientation), tag groups (collapsible), Unownable, Free Card, Scenario Card, dice, Extra Data (add/remove key and value)
- [~] Bulk form: orientation, set, back, back orientation, tags, toggles, Suggest Titles, Suggest Extra Data
- [~] Suggest Title (ID / local OCR / Claude, instructions, scope, separator, title-area picker, progress and Cancel, review with edit, apply)
- [~] Suggest Extra Data (field or new field, reader, instructions, field-area picker, review, apply)

## Tokens
- [x] Add, Auto Add Tokens (folder-to-type rule), reorder, select, delete (toast says Ctrl+Z undoes it), name and type as two fields (saved as `Name|Type`), image chooser (game tokens or folder, Add Image); (NEW) search, duplicate, row menu, draggable divider

## Custom Dice
- [x] Glyphs: add (next free letter), id validation (5 chars, no leading digit/+/-/^, unique), name, colorable, image, reorder, delete
- [x] Dice: add, name, sides (d4-d20), colour (player/fixed), faces text with errors, live face previews, reorder, delete (removes from cards; toast says so), "faces need fixing" badge; (NEW) duplicate, search, glyph insert buttons, one Dice/Glyphs switch instead of a nested tab bar. Still whole-die errors, not per face
- [~] Card dice section on the Cards form (search, counts 1-4, missing die)

## Scenarios
- [x] Add, duplicate (row menu; new ids, remapped zone placements), reorder, delete (Undo toast), name, guide (choose pdf/md into `_scenarios`, clear) — header is one row now
- [~] Zones view (still the old layout inside the Scenarios page): add, delete, reorder, all card and widget zone fields, loads built deck
- [~] Deck Builder (unchanged): slots per deck type, player/scenario card filter, filters and search, owned-quantity limit and toast, count badges, click to add / remove
- [x] Card Placement (toolbar gets a visible Add... button with the same menu as right-click; no inspector yet): players, zoom/pan, add card (library, drag to place), add token, add zone, drag, Ctrl+drag clone, Flip, Size (presets, Set Scale), Delete, Q/E rotate (Ctrl = 45 degrees), F flip, Delete/Backspace, Space preview

## Dialogs and helpers
- [~] List picker, widget scale dialog, token chooser, file picker, colour picker with game colours, Duplicate IDs, Merge Images
