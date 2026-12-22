//! The deck editor: pick a game, then build a deck from its cards (left-click a card to add a
//! copy, right-click to remove one; right-click a deck list row to move it to another deck or
//! remove every copy) and save or open it in the deck library. Port of
//! `src/ui/screens/deck_editor.lua` (`deck_editor_game_select_screen.dart`,
//! `deck_editor_screen.dart`). A deck here starts empty.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::rc::Rc;

use gametable_core::models::{DeckConfig, DeckEntry, GameDefinition, SubDeck};

use crate::app::{Frame, Screen, ScreenCommand};
use crate::data::deck_store::{DeckStore, LocalDeckStore};
use crate::data::settings::keys;
use crate::graphics::draw_list::Color;
use crate::graphics::tessellation::DrawMode;
use crate::screens::deck_library_dialog::{DeckLibraryDialog, LoadDeckResponse, SaveDeckDialog, SaveDeckResponse};
use crate::screens::deck_paste::{PasteOutcome, PasteReview, format_deck_list, parse_deck_list};
use crate::screens::rulebook_viewer::RulebookViewer;
use crate::table::card_pool_grid::{CardZoom, any_card_turned};
use crate::table::card_render::{CARD_HEIGHT, CardDraw, definition_faces, orientation_turns};
use crate::ui::card_filter_bar::CardFilterState;
use crate::ui::components::{EDITOR_TOOLBAR_HEIGHT, ToolbarAction};
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::overlays::{ContextMenu, DialogAction, DialogResponse, DialogSpec, MenuItem, MenuResponse};
use crate::ui::theme::{NEON_CYAN, fixed, with_alpha};
use crate::ui::widgets::{ButtonVariant, Choice, IconButtonOptions, ScrollbarStyle};

/// The deck list's width on the right.
const DECK_PANEL_WIDTH: f32 = 300.0;
const DECK_ROW_HEIGHT: f32 = 56.0;
/// The small picture at the start of a deck list row.
const DECK_ROW_THUMBNAIL_HEIGHT: f32 = 44.0;
const DECK_ROW_THUMBNAIL_WIDTH: f32 = 44.0;
const DECK_ROW_BUTTON_SIZE: f32 = 32.0;

/// One deck the game builds: a distinct `deckType` of its deck-building zones.
#[derive(Debug, Clone, PartialEq)]
pub struct DeckSlot {
    pub deck_type: String,
    /// The first zone using this deck type names it.
    pub label: String,
    /// Required unless every zone using it is `deckOptional`.
    pub required: bool,
}

/// `buildSlots(game)`: one slot per distinct deck type, or a single implicit `main_deck`.
pub fn build_slots(game: &GameDefinition) -> Vec<DeckSlot> {
    let mut slots: Vec<DeckSlot> = Vec::new();
    for zone in game.deck_building_zones() {
        match slots.iter_mut().find(|slot| slot.deck_type == zone.deck_type) {
            Some(slot) => slot.required = slot.required || !zone.deck_optional,
            None => slots.push(DeckSlot {
                deck_type: zone.deck_type.clone(),
                label: zone.name.clone(),
                required: !zone.deck_optional,
            }),
        }
    }
    if slots.is_empty() {
        slots.push(DeckSlot { deck_type: "main_deck".to_string(), label: "Deck".to_string(), required: true });
    }
    slots
}

/// Copies per card in the order they were first added (what the list shows and the file keeps).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeckQuantities {
    pub order: Vec<String>,
    pub quantity: HashMap<String, i64>,
}

impl DeckQuantities {
    pub fn total(&self) -> i64 {
        self.order.iter().map(|id| self.quantity[id]).sum()
    }

    fn add(&mut self, id: &str) {
        if !self.quantity.contains_key(id) {
            self.order.push(id.to_string());
        }
        *self.quantity.entry(id.to_string()).or_insert(0) += 1;
    }

    fn remove_one(&mut self, id: &str) {
        let Some(current) = self.quantity.get(id).copied() else { return };
        if current <= 1 {
            self.quantity.remove(id);
            self.order.retain(|existing| existing != id);
        } else {
            self.quantity.insert(id.to_string(), current - 1);
        }
    }
}

/// Every deck's cards at one moment, for Undo and Redo. Which deck is shown is not part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeckSnapshot {
    quantities_by_slot: HashMap<String, DeckQuantities>,
    is_starter: bool,
}

/// The most Undo steps kept.
const MOST_UNDO_STEPS: usize = 200;

/// The deck being built, separate from drawing so it can be tested.
pub struct DeckBuilder {
    pub game: Rc<GameDefinition>,
    pub slots: Vec<DeckSlot>,
    pub quantities_by_slot: HashMap<String, DeckQuantities>,
    pub active_deck_type: String,
    /// Collection mode: definition id -> copies owned.
    pub owned_quantities: Option<HashMap<String, i64>>,
    pub is_starter: bool,
}

impl DeckBuilder {
    pub fn new(game: Rc<GameDefinition>, owned_quantities: Option<HashMap<String, i64>>) -> DeckBuilder {
        let slots = build_slots(&game);
        let quantities_by_slot = slots.iter().map(|slot| (slot.deck_type.clone(), DeckQuantities::default())).collect();
        let active_deck_type = slots[0].deck_type.clone();
        DeckBuilder { game, slots, quantities_by_slot, active_deck_type, owned_quantities, is_starter: false }
    }

    pub fn snapshot(&self) -> DeckSnapshot {
        DeckSnapshot { quantities_by_slot: self.quantities_by_slot.clone(), is_starter: self.is_starter }
    }

    pub fn restore(&mut self, snapshot: DeckSnapshot) {
        self.quantities_by_slot = snapshot.quantities_by_slot;
        self.is_starter = snapshot.is_starter;
    }

    /// Adds up to `count` copies of `id` to the deck `deck_type`, stopping where the collection runs
    /// out. Returns how many went in.
    pub fn add_copies_to(&mut self, deck_type: &str, id: &str, count: i64) -> i64 {
        let mut added = 0;
        for _ in 0..count {
            if self.owned_limit(id).is_some_and(|limit| self.copies_in_deck(id) >= limit) {
                break;
            }
            let Some(quantities) = self.quantities_by_slot.get_mut(deck_type) else { break };
            quantities.add(id);
            added += 1;
        }
        added
    }

    /// Empties one deck.
    pub fn clear_deck(&mut self, deck_type: &str) {
        if let Some(quantities) = self.quantities_by_slot.get_mut(deck_type) {
            *quantities = DeckQuantities::default();
        }
    }

    pub fn active(&self) -> &DeckQuantities {
        &self.quantities_by_slot[&self.active_deck_type]
    }

    /// `E:copiesInDeck(id)`: copies across every slot (collection limits are per deck).
    pub fn copies_in_deck(&self, id: &str) -> i64 {
        self.quantities_by_slot.values().map(|quantities| quantities.quantity.get(id).copied().unwrap_or(0)).sum()
    }

    /// `E:ownedLimit(id)`: copies a collection allows, or `None` when unlimited.
    pub fn owned_limit(&self, id: &str) -> Option<i64> {
        let owned = self.owned_quantities.as_ref()?;
        if self.game.card_by_id(id).is_some_and(|card| card.unownable || card.is_free_card) {
            return None;
        }
        Some(owned.get(id).copied().unwrap_or(0))
    }

    /// `E:addCopy(id)`: returns the message to show when the collection has no more copies.
    pub fn add_copy(&mut self, id: &str) -> Result<(), String> {
        if let Some(limit) = self.owned_limit(id)
            && self.copies_in_deck(id) >= limit
        {
            return Err(format!("You only own {limit}{} of that card.", if limit == 1 { " copy" } else { " copies" }));
        }
        if let Some(quantities) = self.quantities_by_slot.get_mut(&self.active_deck_type) {
            quantities.add(id);
        }
        Ok(())
    }

    /// `E:removeCopy(id)`.
    pub fn remove_copy(&mut self, id: &str) {
        if let Some(quantities) = self.quantities_by_slot.get_mut(&self.active_deck_type) {
            quantities.remove_one(id);
        }
    }

    /// Takes every copy of `id` out of the deck being shown (a GameTable addition).
    pub fn remove_all_copies(&mut self, id: &str) {
        if let Some(quantities) = self.quantities_by_slot.get_mut(&self.active_deck_type) {
            quantities.quantity.remove(id);
            quantities.order.retain(|existing| existing != id);
        }
    }

    /// Moves every copy of `id` from the deck being shown to the deck `target_deck_type`, adding
    /// to any copies already there (a GameTable addition). The total copies are unchanged, so
    /// collection limits still hold.
    pub fn move_all_copies(&mut self, id: &str, target_deck_type: &str) {
        if target_deck_type == self.active_deck_type || !self.quantities_by_slot.contains_key(target_deck_type) {
            return;
        }
        let Some(copies_moved) = self.active().quantity.get(id).copied() else { return };
        self.remove_all_copies(id);
        let target = self.quantities_by_slot.get_mut(target_deck_type).expect("checked above");
        if !target.quantity.contains_key(id) {
            target.order.push(id.to_string());
        }
        *target.quantity.entry(id.to_string()).or_insert(0) += copies_moved;
    }

    /// `E:buildDeckConfig()`.
    pub fn deck_config(&self) -> DeckConfig {
        let subdecks = self
            .slots
            .iter()
            .map(|slot| {
                let quantities = &self.quantities_by_slot[&slot.deck_type];
                let entries =
                    quantities.order.iter().map(|id| DeckEntry::new(id.clone(), quantities.quantity[id])).collect();
                SubDeck::new(slot.deck_type.clone(), entries)
            })
            .collect();
        let mut deck = DeckConfig::new(self.game.id.clone(), subdecks);
        deck.is_starter = self.is_starter;
        deck
    }

    /// Empties every slot and goes back to the first one, as a freshly opened editor (a GameTable
    /// addition, for New Deck). The collection's owned copies stay as they are.
    pub fn clear(&mut self) {
        for quantities in self.quantities_by_slot.values_mut() {
            *quantities = DeckQuantities::default();
        }
        self.active_deck_type = self.slots[0].deck_type.clone();
        self.is_starter = false;
    }

    /// The labels of required decks that are still empty (Save refuses until they have cards).
    pub fn missing_required(&self) -> Vec<String> {
        self.slots
            .iter()
            .filter(|slot| slot.required && self.quantities_by_slot[&slot.deck_type].total() == 0)
            .map(|slot| slot.label.clone())
            .collect()
    }

    /// `E:loadDeck(deck)`: replaces every slot with the deck's entries, skipping cards this game
    /// no longer has. Returns the messages to show.
    pub fn load_deck(&mut self, deck: &DeckConfig) -> Vec<String> {
        if deck.game_id != self.game.id {
            return vec![format!("That deck is for a different game ({}).", deck.game_id)];
        }
        for slot in &self.slots {
            let mut quantities = DeckQuantities::default();
            for entry in deck.entries_for(&slot.deck_type) {
                if self.game.card_by_id(&entry.definition_id).is_some() {
                    if !quantities.quantity.contains_key(&entry.definition_id) {
                        quantities.order.push(entry.definition_id.clone());
                    }
                    quantities.quantity.insert(entry.definition_id.clone(), entry.quantity);
                }
            }
            self.quantities_by_slot.insert(slot.deck_type.clone(), quantities);
        }
        self.is_starter = deck.is_starter;
        self.clamp_to_collection().into_iter().collect()
    }

    /// `E:clampToCollection()`: trims copies beyond what the collection owns (later slots give
    /// way first).
    fn clamp_to_collection(&mut self) -> Option<String> {
        self.owned_quantities.as_ref()?;
        let mut trimmed = 0;
        for slot_index in (0..self.slots.len()).rev() {
            let deck_type = self.slots[slot_index].deck_type.clone();
            let order = self.quantities_by_slot[&deck_type].order.clone();
            for id in order.iter().rev() {
                let Some(limit) = self.owned_limit(id) else { continue };
                let over = self.copies_in_deck(id) - limit;
                if over <= 0 {
                    continue;
                }
                let quantities = self.quantities_by_slot.get_mut(&deck_type).expect("slot");
                let cut = over.min(quantities.quantity[id]);
                trimmed += cut;
                let left = quantities.quantity[id] - cut;
                if left <= 0 {
                    quantities.quantity.remove(id);
                    quantities.order.retain(|existing| existing != id);
                } else {
                    quantities.quantity.insert(id.clone(), left);
                }
            }
        }
        (trimmed > 0).then(|| format!("Removed {trimmed} card(s) your collection doesn't have."))
    }

    /// `E:visibleCards()`: the filtered pool; in collection mode only owned, unownable and free
    /// cards.
    pub fn visible_card_ids(&self, filters: &CardFilterState) -> Vec<String> {
        filters
            .visible(&self.game)
            .into_iter()
            .filter(|card| {
                self.owned_quantities.as_ref().is_none_or(|owned| {
                    card.unownable || card.is_free_card || owned.get(&card.id).copied().unwrap_or(0) > 0
                })
            })
            .map(|card| card.id.clone())
            .collect()
    }
}

/// The line under the deck picker once the deck is complete: the totals when the game has several
/// decks, otherwise how to change copies.
fn deck_status_text(builder: &DeckBuilder) -> String {
    if builder.slots.len() > 1 {
        let in_this_deck = builder.active().total();
        let in_all: i64 = builder.quantities_by_slot.values().map(DeckQuantities::total).sum();
        return format!("{in_this_deck} here, {in_all} in all decks");
    }
    "Left-click a card to add it, right-click to remove one".to_string()
}

pub struct DeckEditor {
    builder: DeckBuilder,
    /// For a GameTable server's decks (Phase 10); the local library otherwise.
    store: Option<Box<dyn DeckStore>>,
    filters: CardFilterState,
    /// The card pool's zoom slider (GameTable addition).
    card_zoom: CardZoom,
    rulebook: RulebookViewer,
    hovered_id: Option<String>,
    open_dialog: Option<DeckLibraryDialog>,
    save_dialog: Option<SaveDeckDialog>,
    /// The deck as it was when the editor opened, or last opened or saved, to tell whether there
    /// are unsaved changes (GameTable addition).
    saved_deck: DeckConfig,
    /// Set while the "Unsaved Changes" prompt is shown.
    pending_leave: Option<LeaveAction>,
    /// The right-click menu of a deck list row, with the card it is for.
    deck_row_menu: Option<(ContextMenu<DeckRowMenuAction>, String)>,
    /// The deck as it was before each change, newest last.
    undo_steps: Vec<DeckSnapshot>,
    redo_steps: Vec<DeckSnapshot>,
    /// A pasted deck list being matched to cards, while lines still need an answer.
    paste_review: Option<PasteReview>,
}

/// A choice in a deck list row's right-click menu.
#[derive(Debug, Clone, PartialEq)]
enum DeckRowMenuAction {
    /// Move every copy to the deck with this deck type.
    MoveTo(String),
    RemoveAllCopies,
}

/// What the user was doing when the unsaved-changes prompt appeared; carried out on "Discard".
#[derive(Debug, Clone, Copy, PartialEq)]
enum LeaveAction {
    Back,
    Quit,
    /// Open Deck, which replaces the deck being edited.
    OpenDeck,
    /// New Deck, which empties the deck being edited.
    NewDeck,
}

impl DeckEditor {
    /// `E.new(game, opts)`: `store` and `owned_quantities` are for a GameTable server.
    pub fn new(
        game: GameDefinition,
        store: Option<Box<dyn DeckStore>>,
        owned_quantities: Option<HashMap<String, i64>>,
    ) -> DeckEditor {
        let filters = CardFilterState::new(&game);
        let rulebook = RulebookViewer::new(&game);
        let builder = DeckBuilder::new(Rc::new(game), owned_quantities);
        DeckEditor {
            saved_deck: builder.deck_config(),
            pending_leave: None,
            deck_row_menu: None,
            undo_steps: Vec::new(),
            redo_steps: Vec::new(),
            paste_review: None,
            builder,
            store,
            filters,
            card_zoom: CardZoom::new(keys::DECK_EDITOR_CARD_ZOOM),
            rulebook,
            hovered_id: None,
            open_dialog: None,
            save_dialog: None,
        }
    }

    pub fn builder_mut(&mut self) -> &mut DeckBuilder {
        &mut self.builder
    }

    /// Runs `change` on the deck and, when it did change something, keeps the deck as it was so
    /// Undo can bring it back.
    fn edit_deck<R>(&mut self, change: impl FnOnce(&mut DeckBuilder) -> R) -> R {
        let before = self.builder.snapshot();
        let result = change(&mut self.builder);
        if self.builder.snapshot() != before {
            self.undo_steps.push(before);
            if self.undo_steps.len() > MOST_UNDO_STEPS {
                self.undo_steps.remove(0);
            }
            self.redo_steps.clear();
        }
        result
    }

    fn undo(&mut self) {
        if let Some(previous) = self.undo_steps.pop() {
            self.redo_steps.push(self.builder.snapshot());
            self.builder.restore(previous);
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_steps.pop() {
            self.undo_steps.push(self.builder.snapshot());
            self.builder.restore(next);
        }
    }

    /// A different deck was loaded or started: what came before can't be undone into it.
    fn forget_undo_history(&mut self) {
        self.undo_steps.clear();
        self.redo_steps.clear();
    }

    /// Copies the deck to the clipboard as plain text, one "3 Title" line per card.
    fn copy_deck_list(&mut self, frame: &mut Frame) {
        let game = self.builder.game.clone();
        let decks: Vec<(String, Vec<(String, i64)>)> = self
            .builder
            .slots
            .iter()
            .map(|slot| {
                let quantities = &self.builder.quantities_by_slot[&slot.deck_type];
                let cards = quantities
                    .order
                    .iter()
                    .map(|id| {
                        let title = game.card_by_id(id).map_or(id.clone(), |card| card.card_title.clone());
                        (title, quantities.quantity[id])
                    })
                    .collect();
                (slot.label.clone(), cards)
            })
            .collect();
        let text = format_deck_list(&decks);
        if text.is_empty() {
            frame.ui.toast("The deck is empty, so there is nothing to copy.", None);
            return;
        }
        frame.clipboard.set_text(&text);
        let total: i64 = self.builder.quantities_by_slot.values().map(DeckQuantities::total).sum();
        frame.ui.toast(&format!("Copied {total} cards to the clipboard as a list."), None);
    }

    /// Starts pasting the clipboard's deck list over the deck. Lines that name no card ask which card
    /// was meant before anything changes.
    fn paste_deck_list(&mut self, frame: &mut Frame) {
        let text = frame.clipboard.get_text();
        let lines = parse_deck_list(&text, &self.builder.slots);
        if lines.is_empty() {
            frame.ui.toast("The clipboard has no deck list. Copy one first, with a card title on each line.", None);
            return;
        }
        let review = PasteReview::new(
            lines,
            &self.builder.game,
            &self.builder.active_deck_type,
            self.builder.owned_quantities.as_ref(),
        );
        self.paste_review = Some(review);
    }

    /// Puts the pasted cards into their decks, replacing what those decks held.
    fn apply_paste(&mut self, frame: &mut Frame, outcome: PasteOutcome) {
        if outcome.cards.is_empty() {
            frame.ui.toast("No cards were pasted.", None);
            return;
        }
        let (mut added, mut not_owned) = (0, 0);
        self.edit_deck(|builder| {
            for card in &outcome.cards {
                builder.clear_deck(&card.deck_type);
            }
            for card in &outcome.cards {
                let put_in = builder.add_copies_to(&card.deck_type, &card.card_id, card.count);
                added += put_in;
                not_owned += card.count - put_in;
            }
        });
        let mut message = format!("Pasted {added} cards.");
        if outcome.skipped_lines > 0 {
            message.push_str(&format!(" Skipped {} unmatched lines.", outcome.skipped_lines));
        }
        if not_owned > 0 {
            message.push_str(&format!(" {not_owned} copies are not in your collection."));
        }
        message.push_str(" Ctrl+Z undoes it.");
        frame.ui.toast(&message, None);
    }

    /// Development hook (`GAMETABLE_DECK_SETUP=add,rulebook,leave`): adds one copy of the first five
    /// cards and a second of the first, opens the documents viewer, and/or goes Back (which asks
    /// about unsaved changes).
    pub fn apply_development_setup(&mut self, steps: &str) {
        for step in steps.split(',') {
            match step.trim() {
                "add" => {
                    let ids: Vec<String> =
                        self.builder.game.cards().iter().take(5).map(|card| card.id.clone()).collect();
                    for id in ids.iter().chain(ids.first()) {
                        let _ = self.builder.add_copy(id);
                    }
                }
                "rulebook" => self.rulebook.open_for_development(),
                // As if Back were clicked: shows the Unsaved Changes prompt after `add`.
                "leave" if self.has_unsaved_changes() => self.pending_leave = Some(LeaveAction::Back),
                _ => {}
            }
        }
    }

    fn take_store(&mut self, frame: &Frame) -> Box<dyn DeckStore> {
        self.store.take().unwrap_or_else(|| {
            Box::new(LocalDeckStore::new(frame.paths.decks_folder(frame.settings).to_string_lossy().into_owned()))
        })
    }

    fn with_store<R>(
        &mut self,
        frame: &mut Frame,
        use_store: impl FnOnce(&mut Self, &mut Frame, &mut dyn DeckStore) -> R,
    ) -> R {
        let was_own = self.store.is_some();
        let mut store = self.take_store(frame);
        let result = use_store(self, frame, store.as_mut());
        if was_own {
            self.store = Some(store);
        }
        result
    }

    /// `E:saveDeck()`.
    fn save_deck(&mut self, frame: &mut Frame) {
        let missing = self.builder.missing_required();
        if !missing.is_empty() {
            frame.ui.toast(&format!("Add at least one card to: {} before saving.", missing.join(", ")), None);
            return;
        }
        let deck = self.builder.deck_config();
        // Starter decks are a collection-mode server idea, so no checkbox when cards are owned.
        let show_starter = self.builder.owned_quantities.is_none();
        let game = self.builder.game.clone();
        let dialog =
            self.with_store(frame, |_, frame, store| SaveDeckDialog::new(frame, &game, deck, store, show_starter));
        self.save_dialog = Some(dialog);
    }

    /// `E:openDeck()`: the same deck-tile dialog as at the table.
    fn open_deck(&mut self, frame: &mut Frame) {
        let game = self.builder.game.clone();
        let owned = self.builder.owned_quantities.clone();
        let dialog =
            self.with_store(frame, |_, frame, store| DeckLibraryDialog::new(frame, game, Vec::new(), store, owned));
        self.open_dialog = Some(dialog);
    }

    /// New Deck (a GameTable addition): starts over with an empty deck and cleared card filters
    /// and search, as when the editor first opens. The empty deck counts as saved.
    fn start_new_deck(&mut self) {
        self.builder.clear();
        self.forget_undo_history();
        self.filters = CardFilterState::new(&self.builder.game);
        self.hovered_id = None;
        self.mark_saved();
    }

    fn toggle_rulebook(&mut self, frame: &mut Frame) {
        self.rulebook.toggle(frame);
    }

    /// Whether the deck differs from what it was when last opened or saved.
    pub fn has_unsaved_changes(&self) -> bool {
        self.builder.deck_config() != self.saved_deck
    }

    /// Remembers the deck as it is now as saved.
    fn mark_saved(&mut self) {
        self.saved_deck = self.builder.deck_config();
    }

    /// Carries out `action` now, or asks first when there are unsaved changes.
    fn leave_or_confirm(&mut self, frame: &mut Frame, action: LeaveAction) {
        if self.has_unsaved_changes() {
            self.pending_leave = Some(action);
        } else {
            self.carry_out_leave(frame, action);
        }
    }

    fn carry_out_leave(&mut self, frame: &mut Frame, action: LeaveAction) {
        match action {
            LeaveAction::Back => frame.commands.push(ScreenCommand::Pop),
            LeaveAction::Quit => frame.commands.push(ScreenCommand::Quit),
            LeaveAction::OpenDeck => self.open_deck(frame),
            LeaveAction::NewDeck => self.start_new_deck(),
        }
    }

    /// The "Unsaved Changes" prompt, while one is pending (as the game definition editor's).
    fn draw_unsaved_changes_prompt(&mut self, frame: &mut Frame) {
        let Some(action) = self.pending_leave else { return };
        let message = match action {
            LeaveAction::OpenDeck => {
                "You have unsaved changes to this deck. If you open another deck now, they will be lost."
            }
            LeaveAction::NewDeck => {
                "You have unsaved changes to this deck. If you start a new deck now, they will be lost."
            }
            LeaveAction::Back | LeaveAction::Quit => {
                "You have unsaved changes to this deck. If you leave now, they will be lost."
            }
        };
        let actions = [DialogAction::text("Cancel"), DialogAction::new("Discard Changes", ButtonVariant::Danger)];
        let spec = DialogSpec {
            title: Some("Unsaved Changes"),
            message: Some(message),
            width: 440.0,
            actions: &actions,
            ..DialogSpec::default()
        };
        match frame.dialog("de:unsavedchanges", &spec, |_, _, _, _| 0.0) {
            DialogResponse::Open | DialogResponse::Enter => {}
            DialogResponse::Action(1) => {
                self.pending_leave = None;
                self.carry_out_leave(frame, action);
            }
            _ => self.pending_leave = None,
        }
    }

    fn badge(frame: &mut Frame, center_x: f32, center_y: f32, fill: Color, text: &str, text_color: Color) {
        frame.circle(DrawMode::Fill, center_x, center_y, 11.0, fill);
        let options = TextOptions::new().size(11.0).bold().width(22.0).middle_of(22.0).centered().color(text_color);
        frame.text(text, center_x - 11.0, center_y - 11.0, options);
    }

    /// `E:drawPool`.
    fn draw_pool(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let game = self.builder.game.clone();
        let (filters_bottom, _) =
            frame.card_filters("de", &mut self.filters, &game, x + 12.0, y, width - 24.0, false, &[]);
        let surface = frame.palette().surface;
        // The search field shares its row with the card zoom control at the right.
        let search_width = width - 24.0 - CardZoom::WIDTH - 12.0;
        let row_y = frame.card_search(
            "de",
            &mut self.filters,
            &game,
            x + 12.0,
            filters_bottom + 12.0,
            search_width,
            Some(surface),
            None,
        );
        let zoom = self.card_zoom.control(frame, "de:zoom", x + width - 12.0 - CardZoom::WIDTH, filters_bottom + 12.0);
        let visible = self.builder.visible_card_ids(&self.filters);
        let (grid_y, grid_height) = (row_y, y + height - row_y);
        if visible.is_empty() && self.builder.owned_quantities.is_some() {
            let message = "Your collection has no cards matching these filters. Open packs from the server lobby's \
                           Collection screen.";
            let color = frame.palette().on_surface_variant;
            let options =
                TextOptions::new().width(width - 48.0).middle_of(grid_height.min(200.0)).centered().color(color);
            frame.text(message, x + 24.0, grid_y, options);
        }
        let mut added = None;
        let mut removed = None;
        let builder = &self.builder;
        let mut hovered = None;
        let has_turned_cards = any_card_turned(visible.iter().filter_map(|id| game.card_by_id(id)));
        frame.card_pool_grid(
            "de:pool",
            visible.len(),
            x,
            grid_y,
            width,
            grid_height,
            12.0,
            zoom,
            has_turned_cards,
            |frame, tile| {
                let Some(definition) = game.card_by_id(&visible[tile.index]) else { return };
                let region = frame.ui.region(
                    &format!("de:card:{}", definition.id),
                    tile.center_x - tile.card_width / 2.0,
                    tile.y,
                    tile.card_width,
                    tile.card_height + 6.0 + tile.name_height,
                    RegionOptions::hand(),
                );
                // Collection mode: a green badge counts the owned copies not yet in the deck, and the
                // card dims once they're all used.
                let limit = builder.owned_limit(&definition.id);
                let unused = limit.map(|limit| (limit - builder.copies_in_deck(&definition.id)).max(0));
                let draw =
                    CardDraw::new(Some(definition), true, tile.center_x, tile.card_center_y(), &game.card_backs, None)
                        .scale(tile.card_scale)
                        .alpha(if unused == Some(0) { 0.35 } else { 1.0 })
                        .angle(orientation_turns(definition.orientation) * 2.0 * PI);
                frame.draw_card(&draw);
                let in_deck = builder.active().quantity.get(&definition.id).copied();
                let count = in_deck.or(builder.owned_quantities.as_ref().map(|_| 0));
                if let Some(count) = count {
                    let (badge_x, badge_y) = (tile.center_x + tile.card_width / 2.0 + 6.0 - 11.0, tile.y - 6.0 + 11.0);
                    DeckEditor::badge(
                        frame,
                        badge_x,
                        badge_y,
                        Color::rgba(0.0, 0.0, 0.0, 0.87),
                        &count.to_string(),
                        fixed::WHITE,
                    );
                }
                if let Some(unused) = unused {
                    let (badge_x, badge_y) = (tile.center_x - tile.card_width / 2.0 - 6.0 + 11.0, tile.y - 6.0 + 11.0);
                    DeckEditor::badge(frame, badge_x, badge_y, NEON_CYAN, &unused.to_string(), fixed::BLACK);
                }
                let label = match limit {
                    Some(limit) => {
                        format!("{} ({}/{limit})", definition.card_title, builder.copies_in_deck(&definition.id))
                    }
                    None => definition.card_title.clone(),
                };
                frame.text(&label, tile.x, tile.name_y, tile.name_options());
                if region.hovered {
                    hovered = Some(definition.id.clone());
                }
                if region.clicked {
                    added = Some(definition.id.clone());
                }
                if region.right_clicked {
                    removed = Some(definition.id.clone());
                }
            },
        );
        if hovered.is_some() {
            self.hovered_id = hovered;
        }
        if let Some(id) = added
            && let Err(message) = self.edit_deck(|builder| builder.add_copy(&id))
        {
            frame.ui.toast(&message, None);
        }
        if let Some(id) = removed {
            self.edit_deck(|builder| builder.remove_copy(&id));
        }
    }

    /// `E:drawDeckPanel`.
    fn draw_deck_panel(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        let mut row_y = y;
        let slot_label = |builder: &DeckBuilder, slot: &DeckSlot| {
            let count = builder.quantities_by_slot[&slot.deck_type].total();
            format!("{} -- {count}{}", slot.label, if count == 1 { " card" } else { " cards" })
        };
        if self.builder.slots.len() > 1 {
            // One dropdown picks the deck and shows its name and count.
            let choices: Vec<Choice<String>> = self
                .builder
                .slots
                .iter()
                .map(|slot| Choice::new(slot.deck_type.clone(), slot_label(&self.builder, slot)))
                .collect();
            let options = DropdownOptions { height: Some(40.0), size: Some(14.0), ..DropdownOptions::default() };
            let current = self.builder.active_deck_type.clone();
            self.builder.active_deck_type =
                frame.dropdown("de:slots", x + 12.0, row_y + 12.0, width - 24.0, &choices, current, &options);
            row_y += 12.0 + 40.0 + 12.0;
        } else {
            let label = slot_label(&self.builder, &self.builder.slots[0]);
            frame.text(&label, x + 12.0, row_y + 12.0, TextOptions::new().bold().width(width - 24.0).ellipsis());
            row_y += 12.0 + 20.0 + 12.0;
        }
        // Whether the deck can be saved yet, kept up to date as cards come and go.
        let missing = self.builder.missing_required();
        let (status, status_color) = if missing.is_empty() {
            (deck_status_text(&self.builder), palette.on_surface_variant)
        } else {
            (format!("Add cards to: {}", missing.join(", ")), palette.error)
        };
        let status_options = TextOptions::new().size(12.0).width(width - 24.0).ellipsis().color(status_color);
        frame.text(&status, x + 12.0, row_y - 4.0, status_options);
        row_y += 20.0;
        frame.divider(x, row_y, width, None);
        row_y += 1.0;
        let list_height = y + height - row_y;
        let active = self.builder.active().clone();
        if active.order.is_empty() {
            let options =
                TextOptions::new().width(width).middle_of(list_height).centered().color(palette.on_surface_variant);
            frame.text(
                "Left-click a card to add it,
right-click to remove one",
                x,
                row_y,
                options,
            );
            return;
        }
        let offset = frame.begin_scroll("de:deck", x, row_y, width, list_height);
        let mut remove = None;
        let mut add = None;
        let game = self.builder.game.clone();
        for (index, id) in active.order.iter().enumerate() {
            let item_y = row_y + index as f32 * DECK_ROW_HEIGHT - offset;
            if item_y + DECK_ROW_HEIGHT > row_y && item_y < row_y + list_height {
                let region = frame.ui.region(
                    &format!("de:row:{id}"),
                    x,
                    item_y,
                    width,
                    DECK_ROW_HEIGHT,
                    RegionOptions::default(),
                );
                if region.hovered {
                    frame.fill_rect(x, item_y, width, DECK_ROW_HEIGHT, 0.0, with_alpha(palette.on_surface, 0.08));
                    self.hovered_id = Some(id.clone());
                }
                let definition = game.card_by_id(id);
                if let Some(definition) = definition {
                    let thumbnail_center_x = x + 12.0 + DECK_ROW_THUMBNAIL_WIDTH / 2.0;
                    let thumbnail_center_y = item_y + DECK_ROW_HEIGHT / 2.0;
                    let draw = CardDraw::new(
                        Some(definition),
                        true,
                        thumbnail_center_x,
                        thumbnail_center_y,
                        &game.card_backs,
                        None,
                    )
                    .scale(DECK_ROW_THUMBNAIL_HEIGHT / CARD_HEIGHT)
                    .angle(orientation_turns(definition.orientation) * 2.0 * PI);
                    frame.draw_card(&draw);
                }
                // From the left: thumbnail, title and, below it, the count; then - and + on the right.
                let text_x = x + 12.0 + DECK_ROW_THUMBNAIL_WIDTH + 10.0;
                let buttons_width = 2.0 * DECK_ROW_BUTTON_SIZE + 8.0;
                let text_width = x + width - buttons_width - 12.0 - text_x;
                let title = definition.map_or(id.as_str(), |card| card.card_title.as_str());
                frame.text(title, text_x, item_y + 9.0, TextOptions::new().width(text_width).ellipsis());
                let count_text = format!("×{}", active.quantity[id]);
                let count_options = TextOptions::new().size(12.0).color(palette.on_surface_variant);
                frame.text(&count_text, text_x, item_y + 30.0, count_options);
                let button_y = item_y + (DECK_ROW_HEIGHT - DECK_ROW_BUTTON_SIZE) / 2.0;
                let minus_x = x + width - 12.0 - 2.0 * DECK_ROW_BUTTON_SIZE - 4.0;
                let minus_id = format!("de:less:{id}");
                let minus_options = IconButtonOptions::tooltip("Remove one copy").id(&minus_id);
                if frame.icon_button("remove", minus_x, button_y, &minus_options) {
                    remove = Some(id.clone());
                }
                let plus_id = format!("de:more:{id}");
                let plus_options = IconButtonOptions::tooltip("Add one copy").id(&plus_id);
                if frame.icon_button("add", minus_x + DECK_ROW_BUTTON_SIZE + 4.0, button_y, &plus_options) {
                    add = Some(id.clone());
                }
                if region.right_clicked {
                    let (mouse_x, mouse_y) = frame.ui.mouse();
                    let menu = ContextMenu::new("de:rowmenu", mouse_x, mouse_y, self.deck_row_menu_items());
                    self.deck_row_menu = Some((menu, id.clone()));
                }
            }
        }
        frame.end_scroll("de:deck", active.order.len() as f32 * DECK_ROW_HEIGHT, &ScrollbarStyle::default());
        if let Some(id) = remove {
            self.edit_deck(|builder| builder.remove_copy(&id));
        }
        if let Some(id) = add
            && let Err(message) = self.edit_deck(|builder| builder.add_copy(&id))
        {
            frame.ui.toast(&message, None);
        }
    }

    /// A deck list row's right-click menu: "Move to" each of the game's decks (the one shown is
    /// greyed out), then "Remove All Copies".
    fn deck_row_menu_items(&self) -> Vec<MenuItem<DeckRowMenuAction>> {
        let mut items = Vec::new();
        if self.builder.slots.len() > 1 {
            for slot in &self.builder.slots {
                let item =
                    MenuItem::new(format!("Move to {}", slot.label), DeckRowMenuAction::MoveTo(slot.deck_type.clone()))
                        .disabled(slot.deck_type == self.builder.active_deck_type);
                items.push(item);
            }
            items.push(MenuItem::divider());
        }
        items.push(MenuItem::new("Remove All Copies", DeckRowMenuAction::RemoveAllCopies).icon("delete_outline"));
        items
    }

    /// Shows the deck list row menu while it is open and carries out the choice.
    fn show_deck_row_menu(&mut self, frame: &mut Frame) {
        let Some((menu, card_id)) = &mut self.deck_row_menu else { return };
        match menu.show(frame) {
            MenuResponse::Open => {}
            MenuResponse::Closed => self.deck_row_menu = None,
            MenuResponse::Selected(action) => {
                let card_id = card_id.clone();
                self.deck_row_menu = None;
                match action {
                    DeckRowMenuAction::MoveTo(deck_type) => {
                        self.edit_deck(|builder| builder.move_all_copies(&card_id, &deck_type))
                    }
                    DeckRowMenuAction::RemoveAllCopies => self.edit_deck(|builder| builder.remove_all_copies(&card_id)),
                }
            }
        }
    }

    /// `E:drawPreview`: Space shows the hovered card big, away from the mouse.
    fn draw_preview(&self, frame: &mut Frame) {
        if frame.ui.any_overlay_open() || frame.ui.focus.is_some() || !frame.keyboard.is_down(&["space"]) {
            return;
        }
        let game = &self.builder.game;
        let Some(definition) = self.hovered_id.as_deref().and_then(|id| game.card_by_id(id)) else { return };
        let (screen_width, screen_height) = frame.ui.screen_size();
        let (mouse_x, _) = frame.ui.mouse();
        let faces = definition_faces(definition, &game.card_backs, None);
        frame.draw_card_preview(&faces, &game.card_backs, screen_width, screen_height, mouse_x, None);
    }

    fn show_dialogs(&mut self, frame: &mut Frame) {
        if let Some(mut review) = self.paste_review.take() {
            let game = self.builder.game.clone();
            match review.show(frame, &game) {
                Some(outcome) => self.apply_paste(frame, outcome),
                None => self.paste_review = Some(review),
            }
        }
        if let Some(mut dialog) = self.open_dialog.take() {
            let response = self.with_store(frame, |_, frame, store| dialog.show(frame, store));
            match response {
                LoadDeckResponse::Open => self.open_dialog = Some(dialog),
                LoadDeckResponse::Chosen(deck) => {
                    for message in self.builder.load_deck(&deck) {
                        frame.ui.toast(&message, None);
                    }
                    self.forget_undo_history();
                    self.mark_saved();
                }
                LoadDeckResponse::Closed => {}
            }
        }
        if let Some(mut dialog) = self.save_dialog.take() {
            let game = self.builder.game.clone();
            let response = self.with_store(frame, |_, frame, store| dialog.show(frame, &game, store));
            match response {
                SaveDeckResponse::Open => self.save_dialog = Some(dialog),
                SaveDeckResponse::Saved { .. } => {
                    self.builder.is_starter = dialog.deck().is_starter;
                    self.mark_saved();
                }
                SaveDeckResponse::Closed => {}
            }
        }
    }
}

impl Screen for DeckEditor {
    fn title(&self) -> String {
        "Deck Editor".to_string()
    }

    /// Going back with unsaved changes asks first.
    fn on_back(&mut self, frame: &mut Frame) {
        self.leave_or_confirm(frame, LeaveAction::Back);
    }

    /// Closing the app with unsaved changes asks first (and cancels this quit).
    fn quit(&mut self, _frame: &mut Frame) -> bool {
        if self.has_unsaved_changes() {
            self.pending_leave = Some(LeaveAction::Quit);
            return true;
        }
        false
    }

    fn key_pressed(&mut self, frame: &mut Frame, key: &'static str, is_repeat: bool) {
        if self.rulebook.is_open() {
            if key == "r" && frame.keyboard.ctrl() && !is_repeat {
                self.toggle_rulebook(frame);
            }
            return;
        }
        if !is_repeat && key == "r" && frame.keyboard.ctrl() {
            self.toggle_rulebook(frame);
        }
        let editing_text = frame.ui.focus.is_some();
        let dialog_open = self.paste_review.is_some() || self.open_dialog.is_some() || self.save_dialog.is_some();
        if frame.keyboard.ctrl() && !editing_text && !dialog_open {
            match key {
                "z" if frame.keyboard.shift() => self.redo(),
                "z" => self.undo(),
                "y" => self.redo(),
                _ => {}
            }
        }
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        self.hovered_id = None;
        let title = format!("Edit Deck -- {}", self.builder.game.name);
        let actions = [
            ToolbarAction { icon: "note_add", tooltip: "New Deck", id: Some("de:new"), disabled: false },
            ToolbarAction { icon: "folder_open", tooltip: "Open Deck...", id: Some("de:open"), disabled: false },
            ToolbarAction { icon: "save", tooltip: "Save Deck...", id: Some("de:save"), disabled: false },
            ToolbarAction {
                icon: "undo",
                tooltip: "Undo (Ctrl+Z)",
                id: Some("de:undo"),
                disabled: self.undo_steps.is_empty(),
            },
            ToolbarAction {
                icon: "redo",
                tooltip: "Redo (Ctrl+Y)",
                id: Some("de:redo"),
                disabled: self.redo_steps.is_empty(),
            },
            ToolbarAction { icon: "content_copy", tooltip: "Copy Deck List", id: Some("de:copylist"), disabled: false },
            ToolbarAction {
                icon: "content_paste",
                tooltip: "Paste Deck List (replaces the deck)",
                id: Some("de:pastelist"),
                disabled: false,
            },
        ];
        let clicked = frame.editor_toolbar(x, y, width, &title, &actions);
        let (body_y, body_height) = (y + EDITOR_TOOLBAR_HEIGHT + 1.0, height - EDITOR_TOOLBAR_HEIGHT - 1.0);
        // The deck list on the right; the pool takes the rest.
        let pool_width = width - DECK_PANEL_WIDTH - 1.0;
        frame.ui.push_clip(x, body_y, pool_width, body_height);
        self.draw_pool(frame, x, body_y, pool_width, body_height);
        frame.ui.pop_clip();
        frame.fill_rect(x + pool_width, body_y, 1.0, body_height, 0.0, palette.outline_variant);
        frame.ui.push_clip(x + pool_width + 1.0, body_y, DECK_PANEL_WIDTH, body_height);
        self.draw_deck_panel(frame, x + pool_width + 1.0, body_y, DECK_PANEL_WIDTH, body_height);
        frame.ui.pop_clip();
        self.show_deck_row_menu(frame);
        frame.overlay(|frame| self.draw_preview(frame));
        if self.rulebook.is_open() {
            let close = frame.overlay(|frame| self.rulebook.draw(frame, None));
            if close {
                self.toggle_rulebook(frame);
            }
        }
        match clicked {
            Some(0) => self.leave_or_confirm(frame, LeaveAction::NewDeck),
            Some(1) => self.leave_or_confirm(frame, LeaveAction::OpenDeck),
            Some(2) => self.save_deck(frame),
            Some(3) => self.undo(),
            Some(4) => self.redo(),
            Some(5) => self.copy_deck_list(frame),
            Some(6) => self.paste_deck_list(frame),
            _ => {}
        }
        self.show_dialogs(frame);
        self.draw_unsaved_changes_prompt(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::{CardDefinition, ZoneDefinition};

    fn game() -> GameDefinition {
        let mut game = GameDefinition::new("g", "Game");
        for id in ["a", "b", "c"] {
            game.cards_mut().push(CardDefinition::new(id, id.to_uppercase()));
        }
        let mut free = CardDefinition::new("free", "Free");
        free.is_free_card = true;
        game.cards_mut().push(free);
        let zone = |id: &str, name: &str, deck_type: &str, optional: bool| {
            let mut zone = ZoneDefinition::new(id, name);
            zone.deals_built_deck = true;
            zone.deck_type = deck_type.to_string();
            zone.deck_optional = optional;
            zone
        };
        game.zones = vec![
            zone("draw", "Draw Pile", "main_deck", false),
            zone("side", "Sideboard", "side", true),
            zone("draw2", "Second Pile", "main_deck", true),
        ];
        game
    }

    #[test]
    fn slots_follow_the_deck_building_zones() {
        let slots = build_slots(&game());
        assert_eq!(
            slots,
            vec![
                DeckSlot { deck_type: "main_deck".into(), label: "Draw Pile".into(), required: true },
                DeckSlot { deck_type: "side".into(), label: "Sideboard".into(), required: false },
            ]
        );
        let none = build_slots(&GameDefinition::new("x", "X"));
        assert_eq!(none, vec![DeckSlot { deck_type: "main_deck".into(), label: "Deck".into(), required: true }]);
    }

    #[test]
    fn adding_removing_saving_and_loading() {
        let mut builder = DeckBuilder::new(Rc::new(game()), None);
        assert_eq!(builder.missing_required(), ["Draw Pile"]);
        builder.add_copy("b").unwrap();
        builder.add_copy("a").unwrap();
        builder.add_copy("b").unwrap();
        builder.active_deck_type = "side".into();
        builder.add_copy("c").unwrap();
        builder.remove_copy("c");
        builder.remove_copy("zzz");
        assert!(builder.missing_required().is_empty());
        let deck = builder.deck_config();
        assert_eq!(
            gametable_core::json::encode_compact(&deck.to_json()).unwrap(),
            r#"{"gameId":"g","subdecks":[{"name":"main_deck","entries":[{"definitionId":"b","quantity":2},{"definitionId":"a","quantity":1}]},{"name":"side","entries":[]}]}"#
        );

        let mut other = DeckBuilder::new(Rc::new(game()), None);
        let mut with_missing = deck.clone();
        with_missing.subdecks[0].entries.push(DeckEntry::new("gone", 3));
        assert!(other.load_deck(&with_missing).is_empty());
        assert_eq!(other.quantities_by_slot["main_deck"].order, ["b", "a"]);
        let mut foreign = deck;
        foreign.game_id = "other".into();
        assert_eq!(other.load_deck(&foreign), ["That deck is for a different game (other)."]);
    }

    #[test]
    fn collection_limits() {
        let owned: HashMap<String, i64> = [("a".to_string(), 1), ("b".to_string(), 2)].into_iter().collect();
        let mut builder = DeckBuilder::new(Rc::new(game()), Some(owned));
        builder.add_copy("a").unwrap();
        assert_eq!(builder.add_copy("a"), Err("You only own 1 copy of that card.".to_string()));
        assert_eq!(builder.owned_limit("free"), None);
        builder.add_copy("free").unwrap();
        builder.add_copy("free").unwrap();
        assert_eq!(builder.add_copy("c"), Err("You only own 0 copies of that card.".to_string()));
        let filters = CardFilterState::new(&builder.game);
        assert_eq!(builder.visible_card_ids(&filters), ["a", "b", "free"]);

        let mut deck = DeckConfig::new(
            "g",
            vec![
                SubDeck::new("main_deck", vec![DeckEntry::new("b", 2)]),
                SubDeck::new("side", vec![DeckEntry::new("b", 3)]),
            ],
        );
        deck.is_starter = true;
        assert_eq!(builder.load_deck(&deck), ["Removed 3 card(s) your collection doesn't have."]);
        assert_eq!(builder.quantities_by_slot["main_deck"].quantity["b"], 2);
        assert!(builder.quantities_by_slot["side"].order.is_empty());
        assert!(builder.is_starter);
    }

    /// Draws the editor for one frame in the harness.
    fn draw_editor(harness: &mut crate::app::harness::UiHarness, editor: &mut DeckEditor) {
        harness.frame(|frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0));
    }

    fn pops(harness: &crate::app::harness::UiHarness) -> usize {
        harness.commands.iter().filter(|command| matches!(command, ScreenCommand::Pop)).count()
    }

    #[test]
    fn leaving_an_unchanged_deck_does_not_ask() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        assert!(!editor.has_unsaved_changes());
        harness.frame(|frame| editor.on_back(frame));
        assert_eq!(pops(&harness), 1);
        let mut quit_cancelled = true;
        harness.frame(|frame| quit_cancelled = editor.quit(frame));
        assert!(!quit_cancelled);
    }

    #[test]
    fn leaving_with_unsaved_changes_asks_first() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        editor.builder_mut().add_copy("a").unwrap();
        assert!(editor.has_unsaved_changes());

        // Back: Cancel stays in the editor.
        harness.frame(|frame| editor.on_back(frame));
        assert_eq!(pops(&harness), 0);
        draw_editor(&mut harness, &mut editor);
        harness.click_region("de:unsavedchanges:a1", &mut |frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0));
        assert_eq!(pops(&harness), 0);
        assert!(editor.pending_leave.is_none());

        // Back again: Discard Changes leaves.
        harness.frame(|frame| editor.on_back(frame));
        draw_editor(&mut harness, &mut editor);
        harness.click_region("de:unsavedchanges:a2", &mut |frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0));
        assert_eq!(pops(&harness), 1);

        // Closing the app is held back too.
        let mut quit_cancelled = false;
        harness.frame(|frame| quit_cancelled = editor.quit(frame));
        assert!(quit_cancelled);
        assert_eq!(editor.pending_leave, Some(LeaveAction::Quit));
    }

    /// Clicks the region `id` in the editor, drawing a frame first so it is on screen.
    fn click_in_editor(harness: &mut crate::app::harness::UiHarness, editor: &mut DeckEditor, id: &str) {
        draw_editor(harness, editor);
        harness.click_region(id, &mut |frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0));
    }

    #[test]
    fn open_deck_asks_first_when_the_deck_has_unsaved_changes() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        editor.builder_mut().add_copy("a").unwrap();
        click_in_editor(&mut harness, &mut editor, "de:open");
        assert_eq!(editor.pending_leave, Some(LeaveAction::OpenDeck));
        assert!(editor.open_dialog.is_none(), "the deck list waits for the answer");

        click_in_editor(&mut harness, &mut editor, "de:unsavedchanges:a2");
        assert!(editor.pending_leave.is_none());
        assert!(editor.open_dialog.is_some(), "Discard Changes goes on to the deck list");
        assert_eq!(pops(&harness), 0);
    }

    #[test]
    fn new_deck_empties_the_deck_and_clears_the_search() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        editor.filters.query = "zzz".to_string();

        // Nothing to lose: New Deck starts over at once.
        editor.builder_mut().add_copy("a").unwrap();
        editor.mark_saved();
        click_in_editor(&mut harness, &mut editor, "de:new");
        assert!(editor.pending_leave.is_none());
        assert_eq!(editor.builder.active().total(), 0);
        assert!(editor.filters.query.is_empty(), "the search is cleared");
        assert!(!editor.has_unsaved_changes(), "the new, empty deck counts as saved");

        // Unsaved changes: asks first, and Cancel keeps the deck.
        editor.builder_mut().add_copy("b").unwrap();
        click_in_editor(&mut harness, &mut editor, "de:new");
        assert_eq!(editor.pending_leave, Some(LeaveAction::NewDeck));
        click_in_editor(&mut harness, &mut editor, "de:unsavedchanges:a1");
        assert_eq!(editor.builder.active().total(), 1);

        // Discard Changes empties it.
        click_in_editor(&mut harness, &mut editor, "de:new");
        click_in_editor(&mut harness, &mut editor, "de:unsavedchanges:a2");
        assert_eq!(editor.builder.active().total(), 0);
        assert!(!editor.has_unsaved_changes());
        assert_eq!(pops(&harness), 0);
    }

    #[test]
    fn undo_and_redo_step_through_the_changes() {
        let mut editor = DeckEditor::new(game(), None, None);
        editor.edit_deck(|builder| builder.add_copy("a")).unwrap();
        editor.edit_deck(|builder| builder.add_copy("b")).unwrap();
        // A refused change (nothing changed) is not a step.
        editor.edit_deck(|builder| builder.remove_copy("c"));
        assert_eq!(editor.undo_steps.len(), 2);

        editor.undo();
        assert_eq!(editor.builder.active().order, ["a"]);
        editor.undo();
        assert!(editor.builder.active().order.is_empty());
        editor.redo();
        assert_eq!(editor.builder.active().order, ["a"]);

        // A new change ends the redo line.
        editor.edit_deck(|builder| builder.add_copy("c")).unwrap();
        assert!(editor.redo_steps.is_empty());
        editor.undo();
        assert_eq!(editor.builder.active().order, ["a"]);
    }

    #[test]
    fn a_copied_list_pastes_back_and_can_be_undone() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        editor.builder_mut().add_copy("a").unwrap();
        harness.frame(|frame| {
            frame.clipboard.set_text(
                "# Draw Pile
2 A
1 B

# Sideboard
1 C
",
            );
            editor.paste_deck_list(frame);
        });
        draw_editor(&mut harness, &mut editor);
        assert!(editor.paste_review.is_none(), "every line matched, so nothing to ask");
        assert_eq!(
            editor.builder.quantities_by_slot["main_deck"].quantity["a"], 2,
            "the pasted deck replaces the old one"
        );
        assert_eq!(editor.builder.quantities_by_slot["main_deck"].quantity["b"], 1);
        assert_eq!(editor.builder.quantities_by_slot["side"].quantity["c"], 1);

        editor.undo();
        assert_eq!(editor.builder.quantities_by_slot["main_deck"].quantity["a"], 1);
        assert!(editor.builder.quantities_by_slot["side"].order.is_empty());

        // Copying gives the same list back.
        editor.redo();
        harness.frame(|frame| {
            editor.copy_deck_list(frame);
            assert_eq!(
                frame.clipboard.get_text(),
                "# Draw Pile
2 A
1 B

# Sideboard
1 C
"
            );
        });
    }

    #[test]
    fn an_unmatched_line_asks_which_card_was_meant() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        harness.frame(|frame| {
            frame.clipboard.set_text(
                "1 A
2 Bee
",
            );
            editor.paste_deck_list(frame);
        });
        draw_editor(&mut harness, &mut editor);
        assert_eq!(editor.paste_review.as_ref().map(PasteReview::unmatched_count), Some(1));
        assert_eq!(editor.builder.active().total(), 0, "nothing changes until the question is answered");

        // "B" is offered as a similar title; picking it finishes the paste.
        let row = crate::screens::gamedef::list_picker_dialog::ListPickerDialog::row_id("de:pastefix", "b");
        harness.click_region(&row, &mut |frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0));
        draw_editor(&mut harness, &mut editor);
        assert!(editor.paste_review.is_none());
        assert_eq!(editor.builder.active().quantity["a"], 1);
        assert_eq!(editor.builder.active().quantity["b"], 2);
    }

    #[test]
    fn cancelling_the_question_skips_that_line() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        harness.frame(|frame| {
            frame.clipboard.set_text(
                "1 A
1 Nothing Like It
",
            );
            editor.paste_deck_list(frame);
        });
        draw_editor(&mut harness, &mut editor);
        harness.click_region("de:pastefix:a1", &mut |frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0));
        draw_editor(&mut harness, &mut editor);
        assert!(editor.paste_review.is_none());
        assert_eq!(editor.builder.active().order, ["a"], "the matched card is kept, the unmatched line skipped");
    }

    #[test]
    fn collection_limits_hold_when_pasting() {
        let mut builder = DeckBuilder::new(Rc::new(game()), Some(HashMap::from([("a".to_string(), 1)])));
        assert_eq!(builder.add_copies_to("main_deck", "a", 3), 1);
        assert_eq!(builder.copies_in_deck("a"), 1);
    }

    #[test]
    fn plus_and_minus_on_a_deck_row_change_the_copies() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        editor.builder_mut().add_copy("a").unwrap();
        click_in_editor(&mut harness, &mut editor, "de:more:a");
        assert_eq!(editor.builder.active().quantity["a"], 2);
        click_in_editor(&mut harness, &mut editor, "de:less:a");
        click_in_editor(&mut harness, &mut editor, "de:less:a");
        assert!(editor.builder.active().quantity.get("a").is_none(), "the last copy takes the row away");
    }

    #[test]
    fn moving_and_removing_every_copy() {
        let mut builder = DeckBuilder::new(Rc::new(game()), None);
        for id in ["a", "a", "b"] {
            builder.add_copy(id).unwrap();
        }
        builder.active_deck_type = "side".into();
        builder.add_copy("a").unwrap();
        builder.active_deck_type = "main_deck".into();

        // Moving joins the copies already in the other deck.
        builder.move_all_copies("a", "side");
        assert_eq!(builder.quantities_by_slot["main_deck"].order, ["b"]);
        assert_eq!(builder.quantities_by_slot["side"].quantity["a"], 3);

        // Moving to the deck shown, an unknown deck or a card not in it changes nothing.
        let before = builder.deck_config();
        builder.move_all_copies("b", "main_deck");
        builder.move_all_copies("b", "nowhere");
        builder.move_all_copies("c", "side");
        assert_eq!(builder.deck_config(), before);

        builder.active_deck_type = "side".into();
        builder.remove_all_copies("a");
        assert!(builder.quantities_by_slot["side"].order.is_empty());
        assert_eq!(builder.quantities_by_slot["main_deck"].quantity["b"], 1, "other decks keep their cards");
    }

    /// Right-clicks a deck list row and picks `label` from its menu.
    fn choose_from_row_menu(
        harness: &mut crate::app::harness::UiHarness,
        editor: &mut DeckEditor,
        id: &str,
        label: &str,
    ) {
        let mut draw = |frame: &mut Frame| editor.draw(frame, 0.0, 0.0, 1280.0, 720.0);
        harness.frame(|frame| draw(frame));
        let (row_x, row_y) = harness.region_center(&format!("de:row:{id}")).expect("the row is drawn");
        harness.move_mouse(row_x, row_y);
        harness.frame(|frame| draw(frame));
        harness.press(row_x, row_y, 2, 1);
        harness.frame(|frame| draw(frame));
        harness.release(row_x, row_y, 2);
        harness.frame(|frame| draw(frame));
        let index = ["Move to Draw Pile", "Move to Sideboard", "", "Remove All Copies"]
            .iter()
            .position(|item| *item == label)
            .expect("a menu item");
        harness.click_region(&format!("de:rowmenu:menu1:{}:{label}", index + 1), &mut draw);
    }

    #[test]
    fn right_clicking_a_deck_row_moves_or_removes_the_card() {
        let mut harness = crate::app::harness::UiHarness::new();
        let mut editor = DeckEditor::new(game(), None, None);
        for id in ["a", "a", "b"] {
            editor.builder_mut().add_copy(id).unwrap();
        }
        choose_from_row_menu(&mut harness, &mut editor, "a", "Move to Sideboard");
        assert!(editor.deck_row_menu.is_none());
        assert_eq!(editor.builder.quantities_by_slot["side"].quantity["a"], 2);
        assert_eq!(editor.builder.active().order, ["b"]);

        choose_from_row_menu(&mut harness, &mut editor, "b", "Remove All Copies");
        assert_eq!(editor.builder.active().total(), 0);
        assert_eq!(editor.builder.quantities_by_slot["side"].total(), 2);
    }

    #[test]
    fn saving_or_opening_a_deck_counts_as_saved() {
        let mut editor = DeckEditor::new(game(), None, None);
        editor.builder_mut().add_copy("a").unwrap();
        editor.mark_saved();
        assert!(!editor.has_unsaved_changes());
        editor.builder_mut().remove_copy("a");
        assert!(editor.has_unsaved_changes(), "removing a card is a change");
        editor.builder_mut().add_copy("a").unwrap();
        assert!(!editor.has_unsaved_changes(), "putting it back matches the saved deck again");
    }
}
