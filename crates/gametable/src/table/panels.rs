//! The in-game panels and per-frame drawing of the table. Ports of `drawGameMenu`, `drawLog`,
//! `drawChat`, `drawSearch`, `drawLibrary`, `drawTokenPicker`, `drawPreview`, `drawDragFeedback`
//! and `T:draw` from `src/ui/table/table_screen.lua`.

use std::f32::consts::PI;

use gametable_core::coin::{CoinSide, is_flip_command};
use gametable_core::deck_widget_zones::parse_deck_widget_zone_id;
use gametable_core::dice::{DiceRoll, parse_roll_command};
use gametable_core::models::{
    BoardWidgetInstance, BoardWidgetKind, CardDefinition, CardInstance, CardOrientation, CardZone, LogEntry,
    PlayerRole, SearchTargetType, WidgetSizeOverride, format_elapsed_time, is_card_token_type,
};
use gametable_core::stack_utils::stack_of;
use gametable_core::util::{RandomIndexSource, SystemRandom, trim_lua_whitespace};

use crate::app::Frame;
use crate::data::save_files::local_now;
use crate::graphics::draw_list::Color;
use crate::table::card_pool_grid::{TILE_CARD_HEIGHT, TILE_CARD_WIDTH, TILE_SCALE};
use crate::table::card_render::{
    CARD_HEIGHT, CARD_WIDTH, CardDraw, ImageCardTokenDraw, PreviewFace, orientation_turns, shown_orientation,
};
use crate::table::coin_flip::{CoinFlipAnnouncement, draw_coin_tosses};
use crate::table::dice::draw_dice_tray;
use crate::table::input::{DragSource, DragSourceKind};
use crate::table::menus::TableDialog;
use crate::table::quick_help;
use crate::table::screen::{ChatLine, PickupItem, QUICK_CHAT_FIELD_ID, TableEvent, TableScreen};
use crate::table::view::CUSTOM_DIE_SIZE;
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{self, Weight, fixed};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice, IconButtonOptions, ScrollbarStyle};

const LOG_WIDTH: f32 = 340.0;
const CHAT_WIDTH: f32 = 340.0;
const TOKEN_TILE: f32 = 96.0;
const GRID_NAME_LINES: usize = 3;

const GAME_MENU_PADDING: f32 = 16.0;
/// The panel's title bar, which the height asked of `table_panel` has to include.
const GAME_MENU_PANEL_HEADER_HEIGHT: f32 = 64.0;
const GAME_MENU_BUTTON_HEIGHT: f32 = 40.0;

/// What a Game Menu button does when clicked.
#[derive(Clone, Copy)]
enum GameMenuButton {
    UndoLastAction,
    Leave,
    SaveGame,
    Settings,
    Controls,
    LoadScenario,
}

/// One line of the Game Menu: a section heading, a button, or a row of the kick list.
enum GameMenuRow {
    Heading(&'static str),
    Button { id: &'static str, label: &'static str, icon: &'static str, kind: GameMenuButton },
    NoOtherPlayers,
    Player,
}

impl GameMenuRow {
    fn height(&self) -> f32 {
        match self {
            GameMenuRow::Heading(title) if title.is_empty() => 8.0,
            GameMenuRow::Heading(_) => 32.0,
            GameMenuRow::Button { .. } => GAME_MENU_BUTTON_HEIGHT + 12.0,
            GameMenuRow::NoOtherPlayers => 40.0,
            GameMenuRow::Player => 48.0,
        }
    }
}

/// Lua's `tostring` of a number (e.g. `20`, `12.5`), as counters show their value.
pub fn lua_number_text(number: f64) -> String {
    gametable_core::json::format_like_c_percent_g(number, 14)
}

/// What a practice chat message posts: a command's result, or nothing (post it as typed).
#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalChatReply {
    text: String,
    /// Set for `/roll`, so the dice are thrown.
    dice_roll: Option<DiceRoll>,
    /// Set for `/flip`, so the coin is tossed.
    coin_flip: Option<CoinSide>,
}

/// Practice games run /flip and /roll locally; anything else is posted as typed.
fn local_chat_reply(text: &str, random: &mut dyn RandomIndexSource) -> Option<LocalChatReply> {
    if is_flip_command(text) {
        let side = CoinSide::flip(random);
        return Some(LocalChatReply { text: side.chat_text(), dice_roll: None, coin_flip: Some(side) });
    }
    let dice_roll = DiceRoll::roll(parse_roll_command(text)?, random);
    Some(LocalChatReply { text: dice_roll.chat_text(), dice_roll: Some(dice_roll), coin_flip: None })
}

const WHITE: Color = fixed::WHITE;

impl TableScreen {
    /// `T:drawWidgetFace`: a widget drawn under the pointer while dragged.
    fn draw_widget_face(
        &self,
        frame: &mut Frame,
        widget: &BoardWidgetInstance,
        center_x: f32,
        center_y: f32,
        scale: f32,
    ) {
        let (width, height) = self.widget_instance_size(frame, widget);
        match widget.kind {
            BoardWidgetKind::SimpleCounter => self.counter_face(
                frame,
                widget,
                center_x - width * scale / 2.0,
                center_y - height * scale / 2.0,
                width * scale,
                1.0,
            ),
            BoardWidgetKind::Token | BoardWidgetKind::ImageToken => {
                self.token_face(frame, widget, center_x, center_y, width * scale, 1.0)
            }
            BoardWidgetKind::CardToken => {
                self.card_token_face(frame, widget, center_x, center_y, width * scale, height * scale, 1.0)
            }
            BoardWidgetKind::PackGenerator => self.pack_face(
                frame,
                widget,
                center_x - width * scale / 2.0,
                center_y - height * scale / 2.0,
                width * scale,
                1.0,
            ),
            BoardWidgetKind::CustomDie => {
                self.draw_custom_die_at_rest(frame, widget, (center_x, center_y), width * scale, 0.85)
            }
            BoardWidgetKind::DeckBuilder => frame.fill_rect(
                center_x - width * scale / 2.0,
                center_y - height * scale / 2.0,
                width * scale,
                height * scale,
                8.0 * scale,
                Color::rgba(0.0, 0.0, 0.0, 0.54),
            ),
            _ => {}
        }
    }

    /// A mixed group (cards and card tokens), each offset from the drop point by its distance
    /// from the dragged primary's position.
    #[allow(clippy::too_many_arguments)]
    fn draw_mixed_group(
        &self,
        frame: &mut Frame,
        group: &[PickupItem],
        primary: (f32, f32),
        at: (f32, f32),
        scale: f32,
    ) {
        for item in group {
            match item {
                PickupItem::CardToken(widget) => {
                    let (x, y) = self.to_screen(widget.x, widget.y);
                    self.draw_widget_face(frame, widget, at.0 + x - primary.0, at.1 + y - primary.1, scale);
                }
                PickupItem::Card(card) => {
                    let (x, y) = self.to_screen(card.x, card.y);
                    let angle =
                        self.card_turns(card, self.card_faces_away_from_me(card.owner_id.as_deref())) * 2.0 * PI;
                    let draw =
                        self.card_draw(card, at.0 + x - primary.0, at.1 + y - primary.1).scale(scale).angle(angle);
                    frame.draw_card(&draw);
                }
            }
        }
    }

    /// Widgets attached to any of the anchors riding along with them.
    fn draw_riders(
        &self,
        frame: &mut Frame,
        is_anchor: impl Fn(&str) -> bool,
        primary: (f32, f32),
        at: (f32, f32),
        scale: f32,
    ) {
        for widget in self.state.widgets() {
            if widget.attached_card_id.as_deref().is_some_and(&is_anchor) {
                let (x, y) = self.to_screen(widget.x, widget.y);
                self.draw_widget_face(frame, widget, at.0 + x - primary.0, at.1 + y - primary.1, scale);
            }
        }
    }

    /// Whatever is being dragged, under the pointer.
    fn draw_drag_feedback(&mut self, frame: &mut Frame) {
        if !self.drag.as_ref().is_some_and(|drag| drag.started) {
            return;
        }
        self.update_drag_scale(frame);
        self.refresh_dragged_faces_from_table();
        let Some(drag) = self.drag.clone() else { return };
        let (mouse_x, mouse_y) = frame.ui.mouse();
        let at = (mouse_x + drag.grab.0, mouse_y + drag.grab.1);
        let scale = drag.scale;
        match &drag.source.kind {
            DragSourceKind::Card(source) | DragSourceKind::Pile(source) => {
                if drag.group.len() > 1 {
                    let primary = drag
                        .group
                        .iter()
                        .find(|item| Some(item.instance_id()) == drag.primary_id.as_deref())
                        .unwrap_or(&drag.group[0]);
                    let (x, y) = primary.position();
                    let primary_screen = self.to_screen(x, y);
                    self.draw_mixed_group(frame, &drag.group, primary_screen, at, scale);
                    self.draw_riders(frame, |id| drag.group_ids.contains(id), primary_screen, at, scale);
                } else if let Some(PickupItem::Card(card)) = drag.group.first() {
                    let draw =
                        CardDraw { face_up: card.face_up || source.force_face_up, ..self.card_draw(card, at.0, at.1) }
                            .scale(scale)
                            .angle(drag.angle)
                            .border(source.border);
                    frame.draw_card(&draw);
                }
            }
            DragSourceKind::CardToken(widget) => {
                let anchor = self.to_screen(widget.x, widget.y);
                if drag.group.len() > 1 {
                    self.draw_mixed_group(frame, &drag.group, anchor, at, scale);
                    self.draw_riders(frame, |id| drag.group_ids.contains(id), anchor, at, scale);
                } else {
                    self.draw_widget_face(frame, widget, at.0, at.1, scale);
                    let anchor_id = widget.instance_id.clone();
                    self.draw_riders(frame, |id| id == anchor_id, anchor, at, scale);
                }
            }
            DragSourceKind::Selection { .. } => {
                // Everything keeps its offset from the anchor, at table size.
                let Some((anchor_x, anchor_y)) = self.selection_anchor_world(&drag) else { return };
                let anchor = self.world_to_screen(anchor_x, anchor_y);
                let tint = self.selection_tint(frame);
                for card in &drag.draw_order {
                    let (x, y) = self.to_screen(card.x, card.y);
                    let angle =
                        self.card_turns(card, self.card_faces_away_from_me(card.owner_id.as_deref())) * 2.0 * PI;
                    let draw = self
                        .card_draw(card, at.0 + x - anchor.0, at.1 + y - anchor.1)
                        .scale(self.zoom)
                        .angle(angle)
                        .tint(Some(tint));
                    frame.draw_card(&draw);
                }
                for widget in self.state.widgets() {
                    let rides = widget.attached_card_id.as_ref().is_some_and(|anchor| drag.group_ids.contains(anchor));
                    if drag.token_ids.contains(&widget.instance_id) || rides {
                        let (x, y) = self.to_screen(widget.x, widget.y);
                        self.draw_widget_face(frame, widget, at.0 + x - anchor.0, at.1 + y - anchor.1, self.zoom);
                    }
                }
            }
            DragSourceKind::Widget(widget) | DragSourceKind::Token(widget) => {
                self.draw_widget_face(frame, widget, at.0, at.1, scale)
            }
            DragSourceKind::NewCardToken { image_file } => {
                let widget = BoardWidgetInstance {
                    image_path: image_file.clone(),
                    ..TableScreen::default_widget(BoardWidgetKind::CardToken)
                };
                self.draw_widget_face(frame, &widget, at.0, at.1, scale)
            }
            DragSourceKind::Library { definition_id } => {
                let definition = self.definition(definition_id);
                let draw = CardDraw::new(
                    definition,
                    true,
                    at.0,
                    at.1,
                    &self.game.card_backs,
                    self.game.scenario_card_back_id.as_deref(),
                );
                frame.draw_card(&draw);
            }
            DragSourceKind::ImageToken { image_file } => {
                let widget = BoardWidgetInstance {
                    image_path: Some(image_file.clone()),
                    ..TableScreen::default_widget(BoardWidgetKind::ImageToken)
                };
                self.draw_widget_face(frame, &widget, at.0, at.1, scale);
            }
            DragSourceKind::NewToken => {
                self.draw_widget_face(frame, &TableScreen::default_widget(BoardWidgetKind::Token), at.0, at.1, scale)
            }
            DragSourceKind::NewCustomDie { custom_die_id } => {
                let size = CUSTOM_DIE_SIZE * scale;
                let creator = self.acting_player_id.clone();
                self.draw_dragged_custom_die(frame, custom_die_id, 1, Some(&creator), at, size)
            }
            DragSourceKind::RevealedBagToken { image_path, .. } => {
                let widget = BoardWidgetInstance {
                    image_path: Some(image_path.clone()),
                    size_override: Some(WidgetSizeOverride::NativeImageSize),
                    ..TableScreen::default_widget(BoardWidgetKind::ImageToken)
                };
                self.draw_widget_face(frame, &widget, at.0, at.1, scale);
            }
        }
    }

    /// Opens the panel chrome; returns the content rect and whether close was asked for.
    pub(super) fn table_panel(
        &self,
        frame: &mut Frame,
        id: &str,
        width: f32,
        height: f32,
        title: &str,
        trailing: Option<&str>,
    ) -> (crate::ui::context::Rect, bool) {
        let response = frame.panel(id, width, height, title, trailing, None);
        (response.content, response.close_requested)
    }

    fn draw_game_menu(&mut self, frame: &mut Frame) {
        let kickable: Vec<(String, String)> = if self.can_kick_players {
            self.state
                .players
                .iter()
                .filter(|player| player.role != PlayerRole::Host && player.connected)
                .map(|player| (player.id.clone(), player.name.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let show_load_scenario = self.can_load_scenario && self.game.has_scenarios && !self.game.scenarios.is_empty();
        let rows = self.game_menu_rows(show_load_scenario, kickable.len());
        let height =
            GAME_MENU_PANEL_HEADER_HEIGHT + GAME_MENU_PADDING * 2.0 + rows.iter().map(GameMenuRow::height).sum::<f32>();
        let (content, close) = self.table_panel(frame, "gamemenu", 360.0, height, "Game Menu", None);
        if close {
            self.toggle_game_menu();
        }
        let (x, width) = (content.x + 16.0, content.width - 32.0);
        let mut row_y = content.y + GAME_MENU_PADDING;
        let mut kick_names = kickable.into_iter();
        for row in rows {
            let row_height = row.height();
            match row {
                GameMenuRow::Heading(title) => {
                    let options = TextOptions::new().bold().color(Color::rgba(1.0, 1.0, 1.0, 0.7));
                    frame.text(title, x, row_y + 8.0, options);
                }
                GameMenuRow::Button { id, label, icon, kind } => {
                    let kind_is_undo = matches!(kind, GameMenuButton::UndoLastAction);
                    let options = ButtonOptions {
                        variant: ButtonVariant::Outlined,
                        icon: Some(icon),
                        color: Some(if kind_is_undo && !self.backend.can_undo() {
                            Color::rgba(1.0, 1.0, 1.0, 0.38)
                        } else if id == "gm:leave" {
                            fixed::RED_ACCENT
                        } else {
                            WHITE
                        }),
                        id: Some(id),
                        ..ButtonOptions::default()
                    };
                    let label = if id == "gm:leave" { self.leave_button_label.clone() } else { label.to_string() };
                    if frame.button(&label, x, row_y, Some(width), Some(GAME_MENU_BUTTON_HEIGHT), &options) {
                        self.run_game_menu_button(frame, kind);
                    }
                }
                GameMenuRow::NoOtherPlayers => {
                    let options = TextOptions::new().color(Color::rgba(1.0, 1.0, 1.0, 0.54));
                    frame.text("No other players connected right now.", x, row_y + 8.0, options);
                }
                GameMenuRow::Player => {
                    let Some((player_id, name)) = kick_names.next() else { continue };
                    frame.text(&name, x, row_y, TextOptions::new().middle_of(48.0).color(WHITE));
                    let id = format!("gm:kick:{player_id}");
                    let tooltip = format!("Kick {name}");
                    let options = IconButtonOptions::tooltip(&tooltip).id(&id).color(fixed::RED_ACCENT);
                    if frame.icon_button("person_remove", x + width - 40.0, row_y + 4.0, &options) {
                        self.open_dialog(TableDialog::ConfirmKick { player_id, name });
                    }
                }
            }
            row_y += row_height;
        }
    }

    /// The Game Menu from top to bottom: Game, Table, Players (the host only), then Leave on its own.
    fn game_menu_rows(&self, show_load_scenario: bool, kickable_count: usize) -> Vec<GameMenuRow> {
        let button = |id, label, icon, kind| GameMenuRow::Button { id, label, icon, kind };
        let mut rows = Vec::new();
        let can_undo = self.backend.supports_undo();
        if self.can_save_game || show_load_scenario || can_undo {
            rows.push(GameMenuRow::Heading("Game"));
            if can_undo {
                rows.push(button("gm:undo", "Undo Last Action", "undo", GameMenuButton::UndoLastAction));
            }
            if self.can_save_game {
                rows.push(button("gm:save", "Save Game...", "save", GameMenuButton::SaveGame));
            }
            if show_load_scenario {
                rows.push(button("gm:scenario", "Load Scenario...", "layers", GameMenuButton::LoadScenario));
            }
        }
        rows.push(GameMenuRow::Heading("Table"));
        rows.push(button("gm:settings", "Settings", "settings", GameMenuButton::Settings));
        rows.push(button("gm:controls", "Controls and Help", "keyboard", GameMenuButton::Controls));
        if self.can_kick_players {
            rows.push(GameMenuRow::Heading("Kick a Player"));
            if kickable_count == 0 {
                rows.push(GameMenuRow::NoOtherPlayers);
            }
            rows.extend((0..kickable_count).map(|_| GameMenuRow::Player));
        }
        rows.push(GameMenuRow::Heading(""));
        rows.push(button("gm:leave", "", "logout", GameMenuButton::Leave));
        rows
    }

    /// Practice games only: puts the table back as it was before the last change.
    pub(super) fn undo_last_action(&mut self, frame: &mut Frame) {
        if !self.backend.supports_undo() {
            return;
        }
        if self.backend.undo() {
            self.table_changed_by_input = true;
            self.clear_selection();
            frame.ui.toast("Undid the last action.", None);
        } else {
            frame.ui.toast("Nothing to undo.", None);
        }
    }

    fn run_game_menu_button(&mut self, frame: &mut Frame, button: GameMenuButton) {
        match button {
            GameMenuButton::UndoLastAction => {
                self.undo_last_action(frame);
                self.game_menu_open = false;
            }
            GameMenuButton::Leave => self.open_dialog(TableDialog::ConfirmLeave),
            GameMenuButton::SaveGame => self.events.push(TableEvent::SaveGame),
            GameMenuButton::Settings => {
                let dialog = self.settings_dialog();
                self.open_dialog(dialog);
            }
            GameMenuButton::Controls => self.open_dialog(TableDialog::QuickHelp),
            GameMenuButton::LoadScenario => self.open_dialog(TableDialog::LoadScenario),
        }
    }

    fn draw_log(&mut self, frame: &mut Frame) {
        let entries: Vec<LogEntry> = self.state.log.clone();
        let has_save = self.game.folder_path.is_some();
        let (_, screen_height) = frame.ui.screen_size();
        let top = frame.ui.content_top;
        let (x, y, width, height) = (LOG_WIDTH * (self.log_animation - 1.0), top, LOG_WIDTH, screen_height - top);
        frame.ui.cover(x, y, width, height);
        frame.fill_rect(x, y, width, height, 0.0, fixed::OVERLAY_PANEL);
        frame.text("Game Log", x + 16.0, y + 16.0, TextOptions::new().bold().color(WHITE));
        let list_top = y + 48.0;
        let list_height = height - 48.0 - if has_save { 73.0 } else { 0.0 };
        if entries.is_empty() {
            let options = TextOptions::new()
                .width(width)
                .middle_of(list_height)
                .centered()
                .color(Color::rgba(1.0, 1.0, 1.0, 0.54));
            frame.text("No actions yet.", x, list_top, options);
        } else {
            let font = theme::font(14.0, Weight::Regular);
            let text_width = width - 32.0;
            let prefix_width = frame.fonts.width(font, "[00:00:00] ");
            let line_height = frame.fonts.height(font);
            let mut heights = Vec::with_capacity(entries.len());
            let mut total = 16.0;
            for entry in &entries {
                let (_, lines) = frame.fonts.wrap(font, &entry.message, text_width - prefix_width);
                let entry_height = lines.len().max(1) as f32 * line_height + 4.0;
                heights.push(entry_height);
                total += entry_height;
            }
            if self.log_scroll_to_end {
                frame.ui.scroll_to("log:list", (total - list_height).max(0.0));
                self.log_scroll_to_end = false;
            }
            let offset = frame.begin_scroll("log:list", x, list_top, width, list_height);
            let mut entry_y = list_top + 8.0 - offset;
            for (entry, entry_height) in entries.iter().zip(heights) {
                if entry_y + entry_height > list_top && entry_y < list_top + list_height {
                    let time = format!("[{}] ", format_elapsed_time(entry.elapsed_milliseconds));
                    frame.text(
                        &time,
                        x + 16.0,
                        entry_y + 2.0,
                        TextOptions::new().font(font).color(Color::rgba(1.0, 1.0, 1.0, 0.38)),
                    );
                    let options = TextOptions::new().font(font).width(text_width - prefix_width).color(WHITE);
                    frame.text(&entry.message, x + 16.0 + prefix_width, entry_y + 2.0, options);
                }
                entry_y += entry_height;
            }
            frame.end_scroll("log:list", total, &ScrollbarStyle::default());
        }
        if has_save {
            frame.divider(x, list_top + list_height, width, Some(Color::rgba(1.0, 1.0, 1.0, 0.24)));
            let options = ButtonOptions {
                variant: ButtonVariant::Outlined,
                icon: Some("save_alt"),
                color: Some(WHITE),
                id: Some("log:save"),
                ..ButtonOptions::default()
            };
            let button_width = frame.button_width("Save Log", &options);
            if frame.button(
                "Save Log",
                x + 16.0,
                list_top + list_height + 16.0,
                Some(button_width),
                Some(40.0),
                &options,
            ) {
                self.save_log(frame);
            }
        }
    }

    /// Practice chat: /flip and /roll run locally; anything else stays as a note.
    fn send_local_chat(&mut self, text: &str) {
        let name =
            self.player_by_id(&self.acting_player_id).map_or_else(|| "You".to_string(), |player| player.name.clone());
        let now = local_now();
        let time_label = format!("{:02}:{:02}", now.hour, now.minute);
        let reply = local_chat_reply(text, &mut SystemRandom);
        let posted = reply.as_ref().map_or_else(|| text.to_string(), |reply| reply.text.clone());
        if let Some(dice_roll) = reply.as_ref().and_then(|reply| reply.dice_roll.clone()) {
            self.pending_dice_rolls.push((name.clone(), dice_roll));
        }
        // A flip goes into the game log once the coin lands, not into the chat, to keep the suspense.
        if let Some(side) = reply.and_then(|reply| reply.coin_flip) {
            let flipper_id = self.acting_player_id.clone();
            self.pending_coin_flips.push(CoinFlipAnnouncement { flipper_name: name.clone(), flipper_id, side });
            self.backend_mut().session_mut().log_coin_flip_once_landed(&name, side);
            return;
        }
        self.local_chat.push(ChatLine { time_label, name, text: posted });
    }

    /// Sends a chat message (or / command): through the room in server games, where the server
    /// runs the commands, or into the practice chat, which runs /flip and /roll itself.
    fn send_chat_message(&mut self, text: &str) {
        match &mut self.room_chat {
            Some(chat) => chat.send(text),
            None => {
                let trimmed = trim_lua_whitespace(text).to_string();
                self.send_local_chat(&trimmed);
            }
        }
    }

    /// The centred box Enter opens: Enter sends what was typed and opens the chat panel;
    /// Escape (or clicking away) closes it and throws the text away.
    fn draw_quick_chat(&mut self, frame: &mut Frame) {
        if !self.is_chat_available() || self.game_menu_open {
            self.close_quick_chat();
            return;
        }
        let (screen_width, screen_height) = frame.ui.screen_size();
        let (box_width, box_height) = (440.0, 72.0);
        let box_x = (screen_width - box_width) / 2.0;
        let box_y = (screen_height - box_height) / 2.0;
        frame.ui.cover(box_x, box_y, box_width, box_height);
        frame.fill_rect(box_x, box_y, box_width, box_height, 8.0, fixed::OVERLAY_PANEL);
        frame.theme.force_dark = true;
        let options = TextFieldOptions {
            label_background: Some(fixed::OVERLAY_PANEL),
            max_length: Some(500),
            ..TextFieldOptions::label("Message or /command")
        };
        let mut text = std::mem::take(&mut self.quick_chat_text);
        let field =
            frame.text_field(QUICK_CHAT_FIELD_ID, box_x + 12.0, box_y + 12.0, box_width - 24.0, &mut text, &options);
        frame.theme.force_dark = false;
        self.quick_chat_text = text;

        if field.submitted {
            let message = std::mem::take(&mut self.quick_chat_text);
            if !message.trim().is_empty() {
                self.send_chat_message(&message);
                // A roll's or flip's result shows on its banner, so only other messages open the chat.
                if parse_roll_command(&message).is_none() && !is_flip_command(&message) {
                    self.chat_open = true;
                }
            }
            self.close_quick_chat();
            frame.ui.blur();
            return;
        }
        let field_has_focus = frame.ui.focus.as_deref() == Some(QUICK_CHAT_FIELD_ID);
        if field_has_focus {
            self.quick_chat_has_focus = true;
        } else if self.quick_chat_has_focus {
            self.close_quick_chat();
        }
    }

    /// The chat panel docked to the right edge.
    fn draw_chat(&mut self, frame: &mut Frame) {
        let lines = match &self.room_chat {
            Some(chat) => chat.lines(),
            None => self.local_chat.clone(),
        };
        let (screen_width, screen_height) = frame.ui.screen_size();
        let top = frame.ui.content_top;
        let (x, y, width, height) =
            (screen_width - CHAT_WIDTH * self.chat_animation, top, CHAT_WIDTH, screen_height - top);
        frame.ui.cover(x, y, width, height);
        frame.fill_rect(x, y, width, height, 0.0, fixed::OVERLAY_PANEL);
        frame.text("Chat", x + 16.0, y + 16.0, TextOptions::new().bold().color(WHITE));
        let input_height = 48.0;
        let (list_y, list_height) = (y + 48.0, height - 48.0 - input_height - 24.0);
        let offset = frame.begin_scroll("table:chat", x + 8.0, list_y, width - 16.0, list_height);
        let mut line_y = list_y - offset;
        let text_width = width - 32.0;
        for line in &lines {
            let head = format!("{}  {}", line.time_label, line.name);
            let head_options = TextOptions::new()
                .size(12.0)
                .bold()
                .color(Color::rgba(1.0, 1.0, 1.0, 0.54))
                .width(text_width)
                .ellipsis();
            frame.text(&head, x + 16.0, line_y, head_options);
            line_y += 18.0;
            frame.text(&line.text, x + 16.0, line_y, TextOptions::new().width(text_width).color(WHITE));
            line_y += frame.text_height(&line.text, text_width, 14.0, Weight::Regular) + 10.0;
        }
        let content_height = line_y + offset - list_y;
        frame.end_scroll("table:chat", content_height, &ScrollbarStyle::default());
        if lines.len() != self.seen_chat {
            self.seen_chat = lines.len();
            frame.ui.scroll_to_end("table:chat");
        }
        if lines.is_empty() {
            let options = TextOptions::new()
                .width(width)
                .middle_of(list_height)
                .centered()
                .color(Color::rgba(1.0, 1.0, 1.0, 0.54));
            let placeholder = if self.room_chat.is_some() { "Say hello!" } else { "Try /flip or /roll 2d6" };
            frame.text(placeholder, x, list_y, options);
        }
        // The field draws with the dark palette so typed text reads on this dark panel.
        frame.theme.force_dark = true;
        let options = TextFieldOptions {
            label_background: Some(fixed::OVERLAY_PANEL),
            max_length: Some(500),
            ..TextFieldOptions::label("Message")
        };
        let mut text = std::mem::take(&mut self.chat_text);
        let field = frame.text_field(
            "table:chatinput",
            x + 12.0,
            y + height - input_height - 12.0,
            width - 24.0 - 44.0,
            &mut text,
            &options,
        );
        frame.theme.force_dark = false;
        let blank = text.trim().is_empty();
        let send_options = IconButtonOptions::tooltip("Send").id("table:chatsend").color(WHITE).disabled(blank);
        let send =
            frame.icon_button("send", x + width - 12.0 - 40.0, y + height - input_height - 12.0 + 4.0, &send_options);
        if (field.submitted || send) && !blank {
            self.send_chat_message(&text);
            text.clear();
            frame.ui.focus_field("table:chatinput", false);
        }
        self.chat_text = text;
    }

    /// A grid of card tiles in a panel, laid out like the deck editor's card pool.
    fn draw_card_grid(
        &mut self,
        frame: &mut Frame,
        id: &str,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        count: usize,
        mut draw_tile: impl FnMut(&mut TableScreen, &mut Frame, usize, f32, f32, f32),
    ) {
        let name_height = GRID_NAME_LINES as f32 * frame.fonts.height(theme::font(11.0, Weight::Regular));
        let (max_extent, tile_height, gap) = (TILE_CARD_WIDTH + 24.0, TILE_CARD_HEIGHT + 6.0 + name_height + 4.0, 12.0);
        let inner = width - 24.0;
        let columns = (((inner + gap) / (max_extent + gap)).ceil() as usize).max(1);
        let tile_width = (inner - (columns as f32 - 1.0) * gap) / columns as f32;
        let offset = frame.begin_scroll(id, x, y, width, height);
        for index in 0..count {
            let (column, row) = (index % columns, index / columns);
            let tile_x = x + 12.0 + column as f32 * (tile_width + gap);
            let tile_y = y + 12.0 + row as f32 * (tile_height + gap) - offset;
            if tile_y + tile_height > y && tile_y < y + height {
                draw_tile(self, frame, index, tile_x, tile_y, tile_width);
            }
        }
        let rows = count.div_ceil(columns) as f32;
        frame.end_scroll(id, 24.0 + rows * (tile_height + gap) - gap, &ScrollbarStyle::default());
    }

    fn grid_name(frame: &mut Frame, title: &str, x: f32, y: f32, width: f32) {
        let options = TextOptions::new().size(11.0).width(width).centered().max_lines(GRID_NAME_LINES).color(WHITE);
        frame.text(title, x, y + TILE_CARD_HEIGHT + 6.0, options);
    }

    /// The acting player's open search (a zone or a pile) as a card grid.
    fn draw_search(&mut self, frame: &mut Frame) {
        let Some(search) =
            self.state.searches.iter().find(|search| search.searcher_id == self.acting_player_id).cloned()
        else {
            return;
        };
        let mut cards: Vec<CardInstance>;
        let title;
        if search.target_type == SearchTargetType::Zone {
            cards = self
                .state
                .cards()
                .iter()
                .filter(|card| {
                    card.zone == CardZone::Zone
                        && card.zone_id.as_deref() == Some(search.target_id.as_str())
                        && card.owner_id == search.target_owner_id
                })
                .cloned()
                .collect();
            let real_zone_id = parse_deck_widget_zone_id(&search.target_id)
                .map_or(search.target_id.clone(), |parsed| parsed.real_zone_id.to_string());
            title = self.zone_by_id(&real_zone_id).map_or_else(|| "Zone".to_string(), |zone| zone.name);
        } else {
            cards = stack_of(self.state.cards(), &search.target_id).into_iter().cloned().collect();
            title = "Pile".to_string();
        }
        cards.sort_by(|first, second| second.z_index.cmp(&first.z_index));
        let mut title = title;
        let mut empty_message = "Nothing here to search.";
        if search.is_look_at_top() {
            // Only the cards that were on top when the look began, top first; ones taken out
            // since drop out.
            let looked_at = &search.looked_at_instance_ids;
            cards.retain(|card| looked_at.contains(&card.instance_id));
            cards.sort_by_key(|card| looked_at.iter().position(|id| *id == card.instance_id));
            title = match looked_at.len() {
                1 => format!("{title}: Top Card"),
                count => format!("{title}: Top {count}"),
            };
            empty_message = "You've taken every card you looked at.";
        }
        let (screen_width, screen_height) = frame.ui.screen_size();
        let panel_width = 1280f32.min(screen_width - 40.0);
        let panel_height = 720f32.min(screen_height - frame.ui.content_top - 40.0);
        let trailing = format!("{} card{}", cards.len(), if cards.len() == 1 { "" } else { "s" });
        let (content, close) = self.table_panel(frame, "search", panel_width, panel_height, &title, Some(&trailing));
        if close {
            self.perform(crate::table::actions::TableAction::StopSearch);
        }
        if cards.is_empty() {
            let options = TextOptions::new()
                .width(content.width)
                .middle_of(content.height)
                .centered()
                .color(Color::rgba(1.0, 1.0, 1.0, 0.54));
            frame.text(empty_message, content.x, content.y, options);
            return;
        }
        self.draw_card_grid(
            frame,
            "search:grid",
            content.x,
            content.y,
            content.width,
            content.height,
            cards.len(),
            |table, frame, index, x, y, width| {
                let card = &cards[index];
                let definition = table.definition(&card.definition_id);
                let (center_x, center_y) = (x + width / 2.0, y + TILE_CARD_HEIGHT / 2.0);
                let region = frame.ui.region(
                    &format!("search:{}", card.instance_id),
                    center_x - TILE_CARD_WIDTH / 2.0,
                    y,
                    TILE_CARD_WIDTH,
                    TILE_CARD_HEIGHT,
                    RegionOptions::hand(),
                );
                let angle = definition.map_or(0.0, |definition| orientation_turns(definition.orientation) * 2.0 * PI);
                let alpha = if table.is_dragging(&card.instance_id) { 0.3 } else { 1.0 };
                let draw = CardDraw::new(
                    definition,
                    definition.is_some(),
                    center_x,
                    center_y,
                    &table.game.card_backs,
                    table.game.scenario_card_back_id.as_deref(),
                )
                .scale(TILE_SCALE)
                .angle(angle)
                .alpha(alpha);
                frame.draw_card(&draw);
                let name = definition.map_or(String::new(), |definition| definition.card_title.clone());
                TableScreen::grid_name(frame, &name, x, y, width);
                if region.hovered {
                    table.overlay_hover_id = Some(card.instance_id.clone());
                }
                if region.pressed {
                    let (mouse_x, mouse_y) = frame.ui.mouse();
                    let source = crate::table::input::CardSource {
                        force_face_up: true,
                        ..crate::table::input::CardSource::plain(card.clone())
                    };
                    table.press_source(
                        DragSource::new(DragSourceKind::Card(source), (center_x, center_y), TILE_SCALE),
                        mouse_x,
                        mouse_y,
                    );
                }
            },
        );
    }

    /// The Card Library: filter bar, search and a grid to drag cards onto the table from.
    fn draw_library(&mut self, frame: &mut Frame) {
        let game = self.game.clone();
        let mut visible: Vec<&CardDefinition> = self.library.visible(&game);
        if game.has_scenarios {
            visible.retain(|definition| definition.is_scenario_card == self.library_scenario);
        }
        let visible_ids: Vec<String> = visible.iter().map(|definition| definition.id.clone()).collect();
        let (screen_width, screen_height) = frame.ui.screen_size();
        let panel_width = 1280f32.min(screen_width - 40.0);
        let panel_height = 720f32.min(screen_height - frame.ui.content_top - 40.0);
        frame.theme.force_dark = true;
        let card_count = game.cards().len();
        let trailing =
            format!("{} of {} card{}", visible_ids.len(), card_count, if card_count == 1 { "" } else { "s" });
        let (content, close) =
            self.table_panel(frame, "library", panel_width, panel_height, "Card Library", Some(&trailing));
        if close {
            self.library_open = false;
        }
        let (x, y, width, height) = (content.x, content.y, content.width, content.height);
        let mut row_y = y;
        if game.has_scenarios {
            let choices = [Choice::new(false, "Player Cards"), Choice::new(true, "Scenario Cards")];
            self.library_scenario = frame.segmented(
                "lib:mode",
                x + 16.0,
                row_y,
                width - 32.0,
                &choices,
                self.library_scenario,
                Some(40.0),
                false,
            );
            row_y += 52.0;
        }
        let (filters_bottom, _) =
            frame.card_filters("lib", &mut self.library, &game, x + 16.0, row_y, width - 32.0, false, &[]);
        row_y = filters_bottom + 12.0;
        row_y = frame.card_search(
            "lib",
            &mut self.library,
            &game,
            x + 16.0,
            row_y,
            width - 32.0,
            Some(fixed::OVERLAY_PANEL),
            Some(WHITE),
        ) + 4.0;
        let grid_height = y + height - row_y;
        if visible_ids.is_empty() {
            let options = TextOptions::new()
                .width(width)
                .middle_of(grid_height)
                .centered()
                .color(Color::rgba(1.0, 1.0, 1.0, 0.54));
            frame.text("No cards match the current filters.", x, row_y, options);
        } else {
            self.draw_card_grid(
                frame,
                "library:grid",
                x,
                row_y,
                width,
                grid_height,
                visible_ids.len(),
                |table, frame, index, tile_x, tile_y, tile_width| {
                    let Some(definition) = table.game.card_by_id(&visible_ids[index]).cloned() else { return };
                    let (center_x, center_y) = (tile_x + tile_width / 2.0, tile_y + TILE_CARD_HEIGHT / 2.0);
                    let region = frame.ui.region(
                        &format!("lib:{}", definition.id),
                        center_x - TILE_CARD_WIDTH / 2.0,
                        tile_y,
                        TILE_CARD_WIDTH,
                        TILE_CARD_HEIGHT,
                        RegionOptions::hand(),
                    );
                    let draw = CardDraw::new(
                        Some(&definition),
                        true,
                        center_x,
                        center_y,
                        &table.game.card_backs,
                        table.game.scenario_card_back_id.as_deref(),
                    )
                    .scale(TILE_SCALE)
                    .angle(orientation_turns(definition.orientation) * 2.0 * PI);
                    frame.draw_card(&draw);
                    TableScreen::grid_name(frame, &definition.card_title, tile_x, tile_y, tile_width);
                    if region.hovered {
                        table.library_hover_definition = Some(definition.id.clone());
                    }
                    if region.pressed {
                        let (mouse_x, mouse_y) = frame.ui.mouse();
                        let source = DragSource::new(
                            DragSourceKind::Library { definition_id: definition.id.clone() },
                            (center_x, center_y),
                            1.0,
                        );
                        table.press_source(source, mouse_x, mouse_y);
                    }
                },
            );
        }
        frame.theme.force_dark = false;
    }

    /// The token picker: the colour token, the card token and the game's tokens, by type.
    fn draw_token_picker(&mut self, frame: &mut Frame) {
        let (screen_width, screen_height) = frame.ui.screen_size();
        let panel_width = 900f32.min(screen_width - 40.0);
        let panel_height = 600f32.min(screen_height - frame.ui.content_top - 40.0);
        frame.theme.force_dark = true;
        let types = self.game.token_types();
        if self.token_picker_type != "all" && !types.contains(&self.token_picker_type) {
            self.token_picker_type = "all".to_string();
        }
        enum Entry {
            Color,
            Card,
            Image { name: String, file: String, path: Option<String>, is_card_token: bool },
        }
        let mut entries: Vec<Entry> = Vec::new();
        // The plain colour and card tokens only show under "All".
        if self.token_picker_type == "all" {
            entries.push(Entry::Color);
            entries.push(Entry::Card);
        }
        for (name, file, path, token_type) in self.defined_token_entries() {
            if self.token_picker_type == "all" || token_type.as_deref() == Some(self.token_picker_type.as_str()) {
                let is_card_token = token_type.as_deref().is_some_and(is_card_token_type);
                entries.push(Entry::Image { name, file: file.unwrap_or_default(), path, is_card_token });
            }
        }
        let trailing = format!("{} token{}", entries.len(), if entries.len() == 1 { "" } else { "s" });
        let (content, close) =
            self.table_panel(frame, "tokenPicker", panel_width, panel_height, "Tokens", Some(&trailing));
        if close {
            self.token_picker_open = false;
        }
        let (x, mut y, width, mut height) = (content.x, content.y, content.width, content.height);
        if !types.is_empty() {
            let mut choices = vec![Choice::new("all".to_string(), "All")];
            choices.extend(types.iter().map(|token_type| Choice::new(token_type.clone(), token_type.clone())));
            let options = DropdownOptions { height: Some(40.0), ..DropdownOptions::default() };
            self.token_picker_type = frame.dropdown(
                "tokenPicker:type",
                x + 16.0,
                y,
                220f32.min(width - 32.0),
                &choices,
                self.token_picker_type.clone(),
                &options,
            );
            y += 40.0 + 12.0;
            height -= 40.0 + 12.0;
        }
        let gap = 12.0;
        let columns = (((width - 24.0 + gap) / (TOKEN_TILE + gap)).floor() as usize).max(1);
        let tile_width = (width - 24.0 - (columns as f32 - 1.0) * gap) / columns as f32;
        let name_height = frame.fonts.height(theme::font(11.0, Weight::Regular)) + 4.0;
        let tile_height = TOKEN_TILE + name_height;
        let offset = frame.begin_scroll("tokenPicker:grid", x, y, width, height);
        for (index, entry) in entries.iter().enumerate() {
            let (column, row) = (index % columns, index / columns);
            let tile_x = x + 12.0 + column as f32 * (tile_width + gap);
            let tile_y = y + 12.0 + row as f32 * (tile_height + gap) - offset;
            if tile_y + tile_height <= y || tile_y >= y + height {
                continue;
            }
            let (center_x, center_y) = (tile_x + tile_width / 2.0, tile_y + TOKEN_TILE / 2.0);
            let (id, name) = match entry {
                Entry::Color => ("tokenPicker:color".to_string(), "Color Token".to_string()),
                Entry::Card => ("tokenPicker:cardToken".to_string(), "Card Token".to_string()),
                Entry::Image { name, file, .. } => (format!("tokenPicker:{file}"), name.clone()),
            };
            let region = frame.ui.region(&id, tile_x, tile_y, tile_width, TOKEN_TILE, RegionOptions::hand());
            match entry {
                Entry::Color => {
                    let widget = TableScreen::default_widget(BoardWidgetKind::Token);
                    self.token_face(frame, &widget, center_x, center_y, TOKEN_TILE, 1.0);
                }
                Entry::Card => {
                    let scale = ((tile_width - 8.0) / CARD_WIDTH).min((TOKEN_TILE - 8.0) / CARD_HEIGHT);
                    let widget = TableScreen::default_widget(BoardWidgetKind::CardToken);
                    self.card_token_face(
                        frame,
                        &widget,
                        center_x,
                        center_y,
                        CARD_WIDTH * scale,
                        CARD_HEIGHT * scale,
                        1.0,
                    );
                }
                Entry::Image { path: Some(path), is_card_token: true, .. } => {
                    let (card_width, card_height) = frame.image_card_token_size(path);
                    let scale = ((tile_width - 8.0) / card_width).min((TOKEN_TILE - 8.0) / card_height);
                    let token = ImageCardTokenDraw {
                        scale,
                        ..ImageCardTokenDraw::new(path, true, center_x, center_y, &self.game.card_backs)
                    };
                    frame.draw_image_card_token(&token);
                }
                Entry::Image { path, .. } => {
                    if let Some(texture) = path.as_deref().and_then(|path| frame.images.get(path)) {
                        let scale = (tile_width / texture.width).min(TOKEN_TILE / texture.height);
                        frame.draw_image(
                            texture,
                            center_x - texture.width * scale / 2.0,
                            center_y - texture.height * scale / 2.0,
                            scale,
                            1.0,
                        );
                    }
                }
            }
            let options = TextOptions::new().width(tile_width).centered().size(11.0).max_lines(1).color(WHITE);
            frame.text(&name, tile_x, tile_y + TOKEN_TILE + 2.0, options);
            if region.pressed {
                let (mouse_x, mouse_y) = frame.ui.mouse();
                let kind = match entry {
                    Entry::Color => DragSourceKind::NewToken,
                    Entry::Card => DragSourceKind::NewCardToken { image_file: None },
                    Entry::Image { file, is_card_token: true, .. } => {
                        DragSourceKind::NewCardToken { image_file: Some(file.clone()) }
                    }
                    Entry::Image { file, .. } => DragSourceKind::ImageToken { image_file: file.clone() },
                };
                self.press_source(DragSource::new(kind, (center_x, center_y), 1.0), mouse_x, mouse_y);
            }
        }
        let rows = entries.len().div_ceil(columns) as f32;
        frame.end_scroll("tokenPicker:grid", 24.0 + rows * (tile_height + gap) - gap, &ScrollbarStyle::default());
        frame.theme.force_dark = false;
    }

    /// Space: a big copy of exactly what's visible, in the half of the screen away from the mouse.
    fn draw_preview(&self, frame: &mut Frame) {
        if self.development_preview_die {
            self.draw_hovered_custom_die_preview(frame);
            return;
        }
        if !self.space_down {
            return;
        }
        if let Some(widget) = self.hovered_image_card_token()
            && let Some(image_path) = self.card_token_image_path(&widget)
        {
            let (screen_width, screen_height) = frame.ui.screen_size();
            let (mouse_x, _) = frame.ui.mouse();
            frame.draw_image_card_token_preview(
                &image_path,
                widget.face_up,
                &self.game.card_backs,
                screen_width,
                screen_height,
                mouse_x,
            );
            return;
        }
        let (definition, face_up, orientation) = if let Some(card) = self.hovered_card() {
            let definition = self.definition(&card.definition_id);
            let face_up = (card.face_up || self.hovered_force_face_up) && definition.is_some();
            let orientation = match card.zone {
                CardZone::Table => shown_orientation(
                    definition,
                    !face_up,
                    &self.game.card_backs,
                    self.game.scenario_card_back_id.as_deref(),
                ),
                // Zones can be shown turned; the preview matches what's on screen.
                CardZone::Zone => card
                    .zone_id
                    .as_deref()
                    .and_then(|zone_id| self.zone_by_id(zone_id))
                    .map_or(CardOrientation::Portrait, |zone| zone.orientation),
                CardZone::Hand => CardOrientation::Portrait,
            };
            (definition, face_up, orientation)
        } else if let Some(definition) = self.library_hover_definition.as_deref().and_then(|id| self.definition(id)) {
            (Some(definition), true, definition.orientation)
        } else {
            self.draw_hovered_custom_die_preview(frame);
            return;
        };
        let (screen_width, screen_height) = frame.ui.screen_size();
        let (mouse_x, _) = frame.ui.mouse();
        let faces = [PreviewFace { definition, face_up, orientation }];
        frame.draw_card_preview(
            &faces,
            &self.game.card_backs,
            screen_width,
            screen_height,
            mouse_x,
            self.game.scenario_card_back_id.as_deref(),
        );
    }

    /// `T:draw(x, y, w, h)`: input against last frame's items, the view, then the overlays in
    /// the original's stacking order.
    pub fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        self.read_table_from_session();
        self.show_received_table_pings(frame);
        self.show_received_card_reveals(frame);
        if self.table_rect.is_some() {
            self.table_changed_by_input = false;
            self.process_input(frame);
            // A drop ends the drag and moves the card in the same frame: draw where it landed,
            // not where the copy taken before input still has it.
            if self.table_changed_by_input {
                self.read_table_from_session();
            }
        }
        self.library_hover_definition = None;
        self.dice_library_hover = None;
        let chat_squeeze = if self.is_chat_available() { CHAT_WIDTH * self.chat_animation } else { 0.0 };
        let log_squeeze = LOG_WIDTH * self.log_animation;
        self.draw_view(frame, x + log_squeeze, y, width - log_squeeze - chat_squeeze, height);
        self.previous_items = std::mem::take(&mut self.items);
        if self.my_search_open() {
            frame.overlay(|frame| self.draw_search(frame));
        }
        if self.library_open {
            frame.overlay(|frame| self.draw_library(frame));
        }
        if self.token_picker_open {
            frame.overlay(|frame| self.draw_token_picker(frame));
        }
        if self.dice_library_open {
            frame.overlay(|frame| self.draw_dice_library(frame));
        }
        if self.log_animation > 0.001 {
            frame.overlay(|frame| self.draw_log(frame));
        }
        if self.rulebook.is_open() {
            let scenario = self.active_scenario_with_guide();
            let close = frame.overlay(|frame| self.rulebook.draw(frame, scenario.as_ref()));
            if close {
                self.rulebook.toggle(frame);
            }
        }
        if self.game_menu_open {
            frame.overlay(|frame| self.draw_game_menu(frame));
        }
        if self.is_chat_available() && self.chat_animation > 0.001 {
            frame.overlay(|frame| self.draw_chat(frame));
        }
        if self.quick_chat_open {
            frame.overlay(|frame| self.draw_quick_chat(frame));
        }
        self.notice_new_custom_die_rolls(frame);
        if std::mem::take(&mut self.development_roll_dice) {
            let all: Vec<String> = self
                .state
                .widgets()
                .iter()
                .filter(|widget| widget.kind == BoardWidgetKind::CustomDie)
                .map(|widget| widget.instance_id.clone())
                .collect();
            self.roll_custom_dice(all);
        }
        if !self.custom_die_throws.is_empty() {
            frame.overlay(|frame| self.draw_custom_die_throws(frame));
        }
        if !self.dice_tray.is_empty() {
            frame.overlay(|frame| draw_dice_tray(frame, &self.dice_tray));
        }
        if !self.coin_tosses.is_empty() {
            frame.overlay(|frame| draw_coin_tosses(frame, &self.coin_tosses));
        }
        frame.overlay(|frame| self.draw_drag_feedback(frame));
        if !self.card_reveals_showing.is_empty() {
            frame.overlay(|frame| self.draw_card_reveal(frame));
        }
        // The card preview renders above everything, chat included.
        frame.overlay(|frame| self.draw_preview(frame));
        if std::mem::take(&mut self.development_load_deck)
            && let Some(zone) = self.game.zones.iter().find(|zone| zone.deals_built_deck && !zone.shared).cloned()
        {
            self.open_load_deck_for_development(frame, zone);
        }
        if self.dialog.is_none() && !self.game_menu_open {
            let wants_full_help = frame.overlay(|frame| quick_help::draw_first_time_hint(frame, x, y, width));
            if wants_full_help {
                self.open_dialog(TableDialog::QuickHelp);
            }
        }
        self.show_menus_and_dialogs(frame);
    }

    /// Copies the session's table and works out everything drawn from it.
    fn read_table_from_session(&mut self) {
        self.snapshot_session();
        self.show_items_riding_on_the_dragged_board();
        self.derive();
        self.refresh_selection();
    }

    /// Seeds the game boards once the table is first shown.
    pub fn enter(&mut self, frame: &Frame) {
        self.seed_boards(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::util::ParkMillerRandom;

    #[test]
    fn practice_chat_commands() {
        let mut random = ParkMillerRandom::with_seed(1);
        let reply_text =
            |text: &str, random: &mut ParkMillerRandom| local_chat_reply(text, random).map(|reply| reply.text);
        assert!(reply_text("/flip", &mut random).is_some_and(|reply| reply.starts_with("flipped: ")));
        assert!(reply_text("/roll d6", &mut random).is_some_and(|reply| reply.starts_with("rolled d6: ")));
        assert!(reply_text("/roll D20  ", &mut random).is_some_and(|reply| reply.starts_with("rolled d20: ")));
        let several = local_chat_reply("/roll 3d6", &mut random).expect("a roll");
        let dice_roll = several.dice_roll.expect("the dice");
        assert_eq!((dice_roll.sides, dice_roll.count()), (6, 3));
        assert_eq!(several.text, dice_roll.chat_text());
        assert_eq!(local_chat_reply("/rolld6", &mut random), None);
        assert_eq!(local_chat_reply("/roll d0", &mut random), None);
        assert_eq!(local_chat_reply("hello", &mut random), None);
        assert_eq!(lua_number_text(20.0), "20");
        assert_eq!(lua_number_text(12.5), "12.5");
    }
}
