//! The active game: the game Home shows and that Host Game, Practice Offline, the Deck Editor and
//! the Game Definition Editor use without asking again. GameTable addition: the original asked
//! for a game in every one of those flows. Remembered between launches by its id.

use gametable_core::models::GameDefinition;

use crate::data::game_library_cache::LoadedGameLibrary;
use crate::data::game_loader::{STANDARD_DECK_ID, load_standard_deck};
use crate::data::settings::Settings;

const ACTIVE_GAME_KEY: &str = "active_game_id";

/// The id of the game the player last chose, if any.
pub fn active_game_id(settings: &Settings) -> Option<String> {
    settings.text(ACTIVE_GAME_KEY).map(str::to_string)
}

/// Remembers `game_id` as the active game (saved to the settings file).
pub fn save_active_game_id(settings: &mut Settings, game_id: &str) {
    settings.set(ACTIVE_GAME_KEY, game_id);
}

/// The active game's definition from the loaded library (the built-in Standard 52-Card Deck
/// isn't in the library folder). `None` when no game was chosen or it's no longer installed.
pub fn resolve_active_game(settings: &Settings, library: &LoadedGameLibrary) -> Option<GameDefinition> {
    let game_id = active_game_id(settings)?;
    if let Some(game) = library.game_by_id(&game_id) {
        return Some(game.clone());
    }
    (game_id == STANDARD_DECK_ID).then(load_standard_deck)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library_with(games: Vec<GameDefinition>) -> LoadedGameLibrary {
        LoadedGameLibrary { folder_path: String::new(), games, errors: Vec::new() }
    }

    #[test]
    fn remembers_and_resolves_the_active_game() {
        let mut settings = Settings::in_memory();
        let library = library_with(vec![GameDefinition::new("lorcana", "Lorcana")]);
        assert_eq!(active_game_id(&settings), None);
        assert!(resolve_active_game(&settings, &library).is_none());

        save_active_game_id(&mut settings, "lorcana");
        assert_eq!(active_game_id(&settings).as_deref(), Some("lorcana"));
        assert_eq!(resolve_active_game(&settings, &library).map(|game| game.name), Some("Lorcana".to_string()));

        // A game that's no longer installed: no active game.
        save_active_game_id(&mut settings, "uninstalled");
        assert!(resolve_active_game(&settings, &library).is_none());

        // The built-in Standard 52-Card Deck isn't in the library folder.
        save_active_game_id(&mut settings, STANDARD_DECK_ID);
        assert_eq!(resolve_active_game(&settings, &library).map(|game| game.id), Some(STANDARD_DECK_ID.to_string()));
    }
}
