//! "Used by" notes for delete toasts: what still points at a thing that was just deleted, so the
//! person knows what Undo would bring back, or what now has a dangling reference.

use gametable_core::models::GameDefinition;

fn counted(count: usize, singular: &str, plural: &str) -> Option<String> {
    (count > 0).then(|| format!("{count} {}", if count == 1 { singular } else { plural }))
}

/// "It was placed on 2 boards." for a game zone (empty text when nothing used it).
pub fn zone_usage_note(game: &GameDefinition, zone_id: &str) -> String {
    let boards = game
        .game_boards
        .iter()
        .filter(|board| board.zone_placements.iter().any(|placement| placement.zone_id == zone_id))
        .count();
    match counted(boards, "board", "boards") {
        Some(boards) => format!(" It was placed on {boards}."),
        None => String::new(),
    }
}

/// "It was in 2 scenarios, 1 deck." for a card (empty text when nothing used it).
pub fn card_usage_note(game: &GameDefinition, card_id: &str) -> String {
    let scenarios = game
        .scenarios
        .iter()
        .filter(|scenario| {
            scenario.placements.iter().any(|placement| placement.definition_id == card_id)
                || scenario
                    .decks
                    .iter()
                    .flat_map(|deck| deck.entries.iter())
                    .any(|entry| entry.definition_id == card_id)
                || scenario
                    .zones
                    .iter()
                    .flat_map(|zone| zone.entries.iter())
                    .any(|entry| entry.definition_id == card_id)
        })
        .count();
    let zones =
        game.zones.iter().filter(|zone| zone.entries.iter().any(|entry| entry.definition_id == card_id)).count();
    let parts: Vec<String> =
        [counted(scenarios, "scenario", "scenarios"), counted(zones, "zone", "zones")].into_iter().flatten().collect();
    if parts.is_empty() { String::new() } else { format!(" It was used in {}.", parts.join(" and ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::{
        BoardZonePlacement, DeckEntry, GameBoardDefinition, Scenario, ScenarioPlacement, ZoneDefinition,
    };

    #[test]
    fn a_zone_placed_on_boards_says_how_many() {
        let mut game = GameDefinition::new("g", "G");
        game.zones.push(ZoneDefinition::new("deck", "Deck"));
        for _ in 0..2 {
            let mut board = GameBoardDefinition::new("mat.png");
            board.zone_placements.push(BoardZonePlacement::new("deck", 0.5, 0.5));
            game.game_boards.push(board);
        }
        assert_eq!(zone_usage_note(&game, "deck"), " It was placed on 2 boards.");
        assert_eq!(zone_usage_note(&game, "other"), "");
    }

    #[test]
    fn a_card_used_by_a_scenario_and_a_zone_says_so() {
        let mut game = GameDefinition::new("g", "G");
        let mut scenario = Scenario::new("s", "S");
        scenario.placements.push(ScenarioPlacement::new("c", 0.5, 0.5));
        game.scenarios.push(scenario);
        let mut zone = ZoneDefinition::new("z", "Z");
        zone.entries.push(DeckEntry::new("c", 1));
        game.zones.push(zone);
        assert_eq!(card_usage_note(&game, "c"), " It was used in 1 scenario and 1 zone.");
        assert_eq!(card_usage_note(&game, "none"), "");
    }
}
