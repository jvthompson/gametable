# Possible future features

Ideas collected after the UI rework (release v0.5.0+62). Nothing here is started. Size: S = under a day, M = a few days, L = a week or more. Risk: Low = isolated to one screen; Medium = touches shared widgets or saved files; High = touches the network protocol or saved games.

## 1. Deck rules per game (M, Medium)
Games define deck rules in the editor (minimum and maximum deck size, copies allowed per card, copy limits by tag such as "1 of each Unique"), and the Deck Builder checks them live ("38 of 40 cards", "3 copies of X, max 2"). Today the status line only knows that a required deck is empty. Needs a new optional field in the game file and a page in the editor. (Part of the game-format rework as declarative deck rules.)

## 2. Deck statistics strip (S, Low)
A collapsible strip in the Deck Builder with counts by tag group (type, faction, cost) as small bars, a total, and a histogram for a chosen numeric field. The data is already on the cards. Pairs with deck rules.

## 3. "What's new" after an update (S, Low)
After the updater installs a new build, the next launch shows the release notes once. Needs the notes text fetched with the release check.

## 4. Find a card on the table (M, Low)
Ctrl+F opens a search over everything on the table and in zones: matches highlight and the camera pans to the first, with a list showing which zone each is in. Could be a fourth tab in the side panel. Reads state only.

## 5. Placement canvas upgrades (M, Low)
Snap to grid, box multi-select, align and distribute, copy and paste placements between scenarios, and arrow-key nudging in the inspector.

## 6. Resizable and remembered side panel (S, Low)
Drag the panel's left edge to resize it; remember its width, tab and open or closed state.

## 7. A usable game log (M, Low)
Filter by player or kind, search, click an entry to highlight the card involved, and a copy-log button.

## 8. Undo in hosted games (L, High)
Extend practice-only undo to hosted and server games with a host request. Needs a design first: what undo means when other players acted since, saved games, spectators, and a protocol change.

## 9. Server administration extras (M, Medium)
Server stats (players online, games running, disk use), a backups page (list and restore the snapshots the deploy script makes), mute or ban a player, and a message-of-the-day editor that applies without a restart.

## 10. Accessibility and input (M, Low)
Remappable table hotkeys, a colour-blind friendly palette for player colours and card highlights, and a high-contrast theme.

## Smaller things
- Per-field "mixed values" markers in the editor's bulk card form (part of the typed-fields stage of the format rework).
- Per-face die errors on the Problems page (needs a core change to say which face).
- A hand test of the macOS build (so far it has only been built and tested on CI).
