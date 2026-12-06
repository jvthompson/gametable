//! An offline practice game where you can act as every seat (click an avatar to switch). Port
//! of `src/ui/screens/practice_game.lua` (`practice_game_screen.dart`).

use std::collections::HashMap;

use gametable_core::color::{ArgbColor, BOARD_WIDGET_COLOR_PALETTE};
use gametable_core::models::{DeckConfig, GameDefinition, PlayerInfo, PlayerRole, SavedGame, TableState};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

use crate::app::{Frame, PlayerProfile, Screen, ScreenCommand};
use crate::data::save_files::{list_save_games, local_now, save_exists, write_save_game};
use crate::platform::discord;
use crate::table::{PracticeBackend, TableEvent, TableOptions, TableScreen};
use crate::ui::save_name_dialog::{ExistingName, SaveNameDialog, SaveNameResponse};
use gametable_core::models::format_iso_local_timestamp;

/// The colours the other practice seats take, in order: red, green and blue first, then orange,
/// purple, yellow and pink, with brown and light grey spare for when your own colour is one of
/// those (a GameTable change: the palette's first swatches are blue grey, white and black, which are hard
/// to tell apart on the table). Enough for all seven opponents in an 8-player game.
const PRACTICE_SEAT_COLORS: [ArgbColor; 9] = [
    BOARD_WIDGET_COLOR_PALETTE[3],
    BOARD_WIDGET_COLOR_PALETTE[6],
    BOARD_WIDGET_COLOR_PALETTE[7],
    BOARD_WIDGET_COLOR_PALETTE[4],
    BOARD_WIDGET_COLOR_PALETTE[8],
    BOARD_WIDGET_COLOR_PALETTE[5],
    BOARD_WIDGET_COLOR_PALETTE[11],
    BOARD_WIDGET_COLOR_PALETTE[9],
    BOARD_WIDGET_COLOR_PALETTE[10],
];

/// Seat 1 is you; the other seats get the next practice seat colour you aren't using (then any
/// unused palette colour).
pub fn build_practice_players(profile: &PlayerProfile, player_count: usize) -> Vec<PlayerInfo> {
    let mut players = vec![PlayerInfo::new("seat1", profile.display_name(), PlayerRole::Host, profile.color)];
    let mut used_colors = vec![profile.color];
    for seat in 2..=player_count {
        let color = PRACTICE_SEAT_COLORS
            .iter()
            .chain(BOARD_WIDGET_COLOR_PALETTE.iter())
            .copied()
            .find(|color| !used_colors.contains(color))
            .unwrap_or(PRACTICE_SEAT_COLORS[0]);
        used_colors.push(color);
        players.push(PlayerInfo::new(format!("seat{seat}"), format!("Player {seat}"), PlayerRole::Host, color));
    }
    players
}

/// The Save Game prompt (`saveNameDialog.open` in `S:saveGame`), for games with a folder.
pub fn save_game_dialog(game: &GameDefinition) -> Option<SaveNameDialog> {
    let folder = game.folder_path.clone()?;
    let game_name = game.name.clone();
    let existing = list_save_games(&folder)
        .into_iter()
        .map(|save| ExistingName {
            name: save.display_name,
            trailing: Some(format!("{} player(s)", save.player_count)),
        })
        .collect();
    let overwrite_name = game_name.clone();
    let mut dialog = SaveNameDialog::new(
        "savegame",
        "Save Game",
        "Save Name",
        existing,
        "Existing saves -- tap to reuse a name",
        format!("No saved games yet for {game_name}."),
        "Overwrite Save?",
        Box::new(move |name| format!("A save named \"{name}\" already exists for {overwrite_name}. Overwrite it?")),
        Box::new(move |name| save_exists(&folder, name)),
    );
    dialog.empty_name_message = Some("Enter a name.".to_string());
    Some(dialog)
}

/// Writes the table's current state (without open searches) as a save, with a snackbar.
pub fn save_table(frame: &mut Frame, table: &TableScreen, name: &str) {
    let Some(folder) = table.game().folder_path.clone() else { return };
    let mut state = table.backend().session().state().clone();
    state.searches.clear();
    let save = SavedGame { saved_at: format_iso_local_timestamp(&local_now()), state };
    match write_save_game(&folder, name, &save) {
        Ok(_) => frame.ui.toast(&format!("Saved \"{name}\""), None),
        Err(error) => frame.ui.toast(&format!("Could not save: {error}"), None),
    }
}

pub struct PracticeGame {
    table: TableScreen,
    save_dialog: Option<SaveNameDialog>,
    entered: bool,
}

impl PracticeGame {
    /// A new practice game: deals the zones; built-deck zones start empty unless decks are given
    /// (each seat loads a deck at the table).
    pub fn new(
        frame: &Frame,
        game: GameDefinition,
        players: Vec<PlayerInfo>,
        deck_configs_by_player_id: HashMap<String, DeckConfig>,
    ) -> PracticeGame {
        let local_player_id = players[0].id.clone();
        let options = DealOptions {
            game,
            players,
            local_player_id,
            deck_configs_by_player_id: Some(&deck_configs_by_player_id),
            shared_deck_configs_by_zone_id: None,
            is_local_practice: true,
        };
        let session = Session::deal_from_zones(options, SessionEnvironment::system());
        PracticeGame::with_session(frame, session)
    }

    /// Resumes a saved game (already remapped to these players).
    pub fn resume(
        frame: &Frame,
        game: GameDefinition,
        players: &[PlayerInfo],
        loaded_state: TableState,
    ) -> PracticeGame {
        let resume_at = loaded_state.log.last().map(|entry| entry.elapsed_milliseconds);
        let mut session = Session::new(game, players[0].id.clone(), loaded_state, true, SessionEnvironment::system());
        // Resume the log clock where the save left off.
        if let Some(elapsed) = resume_at {
            session.resume_log_clock(elapsed);
        }
        PracticeGame::with_session(frame, session)
    }

    fn with_session(frame: &Frame, session: Session) -> PracticeGame {
        let can_save_game = session.game.folder_path.is_some();
        let options = TableOptions {
            backend: Box::new(PracticeBackend { session }),
            is_mirrored: false,
            local_avatar_path: frame.profile.avatar_path.clone(),
            avatar_keys: HashMap::new(),
            leave_button_label: "Leave Game".to_string(),
            leave_confirmation_message: "Leave this practice game and return to the home screen?".to_string(),
            can_save_game,
            can_kick_players: false,
            can_load_scenario: true,
            collection_mode: false,
            spectator: false,
            deck_store: None,
        };
        PracticeGame { table: TableScreen::new(options), save_dialog: None, entered: false }
    }

    pub fn table_mut(&mut self) -> &mut TableScreen {
        &mut self.table
    }

    /// The Save Game prompt over the table.
    fn open_save_dialog(&mut self) {
        self.save_dialog = save_game_dialog(self.table.game());
    }

    fn save_game(&mut self, frame: &mut Frame, name: &str) {
        save_table(frame, &self.table, name);
    }
}

impl Screen for PracticeGame {
    fn title(&self) -> String {
        self.table.game().name.clone()
    }

    fn shows_back(&self) -> bool {
        false
    }

    fn forces_light_theme(&self) -> bool {
        true
    }

    fn update(&mut self, frame: &mut Frame, dt: f32) {
        self.table.update(frame, dt);
        // `S:publishPresence` (repeats are ignored).
        let (connected, total) = self.table.player_counts();
        discord::set_playing(&self.table.game().name, connected, Some(total), None);
    }

    fn leave(&mut self, _frame: &mut Frame) {
        discord::set_idle();
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        if !self.entered {
            self.entered = true;
            self.table.enter(frame);
        }
        self.table.draw(frame, x, y, width, height);
        for event in self.table.take_events() {
            match event {
                TableEvent::LeaveGame => frame.commands.push(ScreenCommand::PopToHome(None)),
                TableEvent::SaveGame => self.open_save_dialog(),
                TableEvent::KickPlayer(_) => {}
            }
        }
        if let Some(dialog) = &mut self.save_dialog {
            match dialog.show(frame, None) {
                SaveNameResponse::Open => {}
                SaveNameResponse::Cancelled => self.save_dialog = None,
                SaveNameResponse::Save(name) => {
                    self.save_dialog = None;
                    self.save_game(frame, &name);
                }
            }
        }
    }

    fn key_pressed(&mut self, frame: &mut Frame, key: &'static str, is_repeat: bool) {
        self.table.key_pressed(frame, key, is_repeat);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practice_seats_are_red_green_and_blue_skipping_your_colour() {
        let (red, green, blue, orange) = (0xFFD32F2F, 0xFF388E3C, 0xFF1976D2, 0xFFF57C00);
        let profile = PlayerProfile { name: " Ann ".into(), color: BOARD_WIDGET_COLOR_PALETTE[0], avatar_path: None };
        let players = build_practice_players(&profile, 4);
        assert_eq!(
            players.iter().map(|player| player.name.as_str()).collect::<Vec<_>>(),
            ["Ann", "Player 2", "Player 3", "Player 4"]
        );
        assert_eq!(players.iter().skip(1).map(|player| player.color).collect::<Vec<_>>(), [red, green, blue]);
        assert_eq!(players[2].id, "seat3");

        // A red player's practice opponents are green, blue and orange.
        let red_profile = PlayerProfile { color: red, ..profile };
        let players = build_practice_players(&red_profile, 4);
        assert_eq!(players.iter().skip(1).map(|player| player.color).collect::<Vec<_>>(), [green, blue, orange]);
    }

    #[test]
    fn eight_practice_seats_never_use_white_black_or_blue_grey() {
        let (white, black, blue_grey) = (0xFFFFFFFF, 0xFF000000, 0xFF455A64);
        let (orange, purple, yellow, pink) = (0xFFF57C00, 0xFF7B1FA2, 0xFFFBC02D, 0xFFEC407A);
        let profile = PlayerProfile { name: "Ann".into(), color: blue_grey, avatar_path: None };
        let players = build_practice_players(&profile, 8);
        let opponent_colors: Vec<_> = players.iter().skip(1).map(|player| player.color).collect();
        assert_eq!(opponent_colors[3..], [orange, purple, yellow, pink]);

        // Whatever the player's own colour, all seven opponents get distinct, easy-to-see colours.
        for &own_color in &BOARD_WIDGET_COLOR_PALETTE {
            let profile = PlayerProfile { color: own_color, ..profile.clone() };
            let players = build_practice_players(&profile, 8);
            let mut colors: Vec<_> = players.iter().map(|player| player.color).collect();
            let opponent_colors = colors.split_off(1);
            assert!(!opponent_colors.iter().any(|color| [white, black, blue_grey].contains(color)));
            assert!(!opponent_colors.contains(&own_color));
            let mut unique = opponent_colors.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), 7);
        }
    }
}
