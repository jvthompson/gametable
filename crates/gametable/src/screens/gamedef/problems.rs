//! The Problems page: things in the game definition that will misbehave in play, found by
//! looking at the data. Nothing here reads files, so it is cheap enough to run after every edit.

use std::collections::HashSet;

use gametable_core::models::{GameDefinition, UNIQUE_CARD_BACK_ID, glyph_id_problem};

use crate::data::gamedef_ops::{cards_outside_sets, duplicate_id_groups};

/// How serious a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Something will not work in play.
    Error,
    /// Something is probably unintended.
    Warning,
}

/// The editor page that can fix a problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemPage {
    Zones,
    Boards,
    Scenarios,
    CustomDice,
    Cards,
    Tokens,
    CardBacks,
}

impl ProblemPage {
    /// The label for the "go there" button.
    pub fn label(self) -> &'static str {
        match self {
            ProblemPage::Zones => "Go to Zones",
            ProblemPage::Boards => "Go to Boards",
            ProblemPage::Scenarios => "Go to Scenarios",
            ProblemPage::CustomDice => "Go to Custom Dice",
            ProblemPage::Cards => "Go to Cards",
            ProblemPage::Tokens => "Go to Tokens",
            ProblemPage::CardBacks => "Go to Card Backs",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub page: ProblemPage,
    pub message: String,
}

fn problem(severity: Severity, page: ProblemPage, message: String) -> Problem {
    Problem { severity, page, message }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("{count} {one}") } else { format!("{count} {many}") }
}

/// Every problem in the game, errors first.
pub fn find_problems(game: &GameDefinition) -> Vec<Problem> {
    let mut found = Vec::new();

    // Zones: ids must be unique, since boards and scenarios refer to them.
    let mut seen_zone_ids = HashSet::new();
    let mut reported = HashSet::new();
    for zone in &game.zones {
        if !seen_zone_ids.insert(zone.id.as_str()) && reported.insert(zone.id.as_str()) {
            found.push(problem(
                Severity::Error,
                ProblemPage::Zones,
                format!(
                    "Zone ID \"{}\" is used by more than one zone, so cards and boards can't tell them apart.",
                    zone.id
                ),
            ));
        }
    }
    let scenario_zone_ids: HashSet<&str> =
        game.scenarios.iter().flat_map(|scenario| scenario.zones.iter().map(|zone| zone.id.as_str())).collect();
    for board in &game.game_boards {
        for placement in &board.zone_placements {
            let known = seen_zone_ids.contains(placement.zone_id.as_str())
                || scenario_zone_ids.contains(placement.zone_id.as_str());
            if !known {
                found.push(problem(
                    Severity::Error,
                    ProblemPage::Boards,
                    format!(
                        "Board \"{}\" places zone \"{}\", which no longer exists.",
                        board.image_path, placement.zone_id
                    ),
                ));
            }
        }
    }

    // Scenarios.
    let card_ids: HashSet<&str> = game.cards().iter().map(|card| card.id.as_str()).collect();
    for scenario in &game.scenarios {
        let own_zone_ids: HashSet<&str> = scenario.zones.iter().map(|zone| zone.id.as_str()).collect();
        for placement in &scenario.zone_placements {
            if !own_zone_ids.contains(placement.zone_id.as_str()) {
                found.push(problem(
                    Severity::Error,
                    ProblemPage::Scenarios,
                    format!(
                        "Scenario \"{}\" places zone \"{}\", which no longer exists.",
                        scenario.name, placement.zone_id
                    ),
                ));
            }
        }
        let missing_placed =
            scenario.placements.iter().filter(|placement| !card_ids.contains(placement.definition_id.as_str())).count();
        if missing_placed > 0 {
            found.push(problem(
                Severity::Error,
                ProblemPage::Scenarios,
                format!(
                    "Scenario \"{}\" places {} that no longer exist.",
                    scenario.name,
                    plural(missing_placed, "card", "cards")
                ),
            ));
        }
        let missing_in_decks = scenario
            .decks
            .iter()
            .flat_map(|deck| deck.entries.iter())
            .filter(|entry| !card_ids.contains(entry.definition_id.as_str()))
            .count();
        if missing_in_decks > 0 {
            found.push(problem(
                Severity::Warning,
                ProblemPage::Scenarios,
                format!(
                    "Scenario \"{}\" has {} in its decks that no longer exist.",
                    scenario.name,
                    plural(missing_in_decks, "entry", "entries")
                ),
            ));
        }
    }

    // Custom dice and glyphs.
    let mut seen_glyph_ids = HashSet::new();
    for glyph in &game.custom_glyphs {
        if let Some(why) = glyph_id_problem(&glyph.glyph_id) {
            found.push(problem(
                Severity::Error,
                ProblemPage::CustomDice,
                format!("Glyph \"{}\" has an id that can't be used ({}).", glyph.name, why.to_lowercase()),
            ));
        } else if !seen_glyph_ids.insert(glyph.glyph_id.as_str()) {
            found.push(problem(
                Severity::Error,
                ProblemPage::CustomDice,
                format!("Glyph id \"{}\" is used by more than one glyph.", glyph.glyph_id),
            ));
        }
    }
    for die in &game.custom_dice {
        if let Err(error) = die.faces(&game.custom_glyphs) {
            found.push(problem(
                Severity::Warning,
                ProblemPage::CustomDice,
                format!("Die \"{}\" has faces that can't be read: {error}.", die.name),
            ));
        }
    }

    // Cards.
    let outside = cards_outside_sets(game).len();
    if outside > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Cards,
            format!("{} in no set, so they won't be saved.", plural(outside, "card is", "cards are")),
        ));
    }
    let duplicate_groups = duplicate_id_groups(game.cards()).len();
    if duplicate_groups > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Cards,
            format!(
                "{} share a card ID with another card (File > Check for Duplicate Card IDs).",
                plural(duplicate_groups, "group of cards", "groups of cards")
            ),
        ));
    }
    let back_ids: HashSet<&str> = game.card_backs.iter().map(|back| back.id.as_str()).collect();
    let missing_backs = game
        .cards()
        .iter()
        .filter(|card| {
            card.card_back_id.as_deref().is_some_and(|id| id != UNIQUE_CARD_BACK_ID && !back_ids.contains(id))
        })
        .count();
    if missing_backs > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Cards,
            format!("{} pick a card back that no longer exists.", plural(missing_backs, "card", "cards")),
        ));
    }
    let die_ids: HashSet<&str> = game.custom_dice.iter().map(|die| die.id.as_str()).collect();
    let missing_dice =
        game.cards().iter().filter(|card| card.dice.iter().any(|id| !die_ids.contains(id.as_str()))).count();
    if missing_dice > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Cards,
            format!("{} come with a die that no longer exists.", plural(missing_dice, "card", "cards")),
        ));
    }

    // Tokens.
    let unnamed = game.tokens.iter().filter(|token| token.display_name().trim().is_empty()).count();
    if unnamed > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Tokens,
            format!("{} have no name.", plural(unnamed, "token", "tokens")),
        ));
    }
    let mut seen_tokens = HashSet::new();
    let mut duplicate_tokens = HashSet::new();
    for token in &game.tokens {
        let name = token.display_name().trim();
        if !name.is_empty() && !seen_tokens.insert((name.to_lowercase(), token.token_type().map(str::to_lowercase))) {
            duplicate_tokens.insert(name.to_string());
        }
    }
    if !duplicate_tokens.is_empty() {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Tokens,
            format!(
                "{} share a name and type with another token.",
                plural(duplicate_tokens.len(), "token name", "token names")
            ),
        ));
    }

    // Card backs without an image.
    let backs_without_image = game.card_backs.iter().filter(|back| back.image_path.is_none()).count();
    if backs_without_image > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::CardBacks,
            format!("{} have no image.", plural(backs_without_image, "card back", "card backs")),
        ));
    }

    // Errors first, otherwise in the order found.
    found.sort_by_key(|problem| problem.severity == Severity::Warning);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::{
        BoardZonePlacement, CardDefinition, CustomDie, GameBoardDefinition, ScenarioZonePlacement, ZoneDefinition,
    };

    fn game() -> GameDefinition {
        GameDefinition::new("game", "Game")
    }

    #[test]
    fn a_clean_game_has_no_problems() {
        let mut game = game();
        game.zones.push(ZoneDefinition::new("deck", "Deck"));
        assert!(find_problems(&game).is_empty());
    }

    #[test]
    fn duplicate_zone_ids_and_orphaned_board_placements_are_errors() {
        let mut game = game();
        game.zones.push(ZoneDefinition::new("deck", "Deck"));
        game.zones.push(ZoneDefinition::new("deck", "Other"));
        let mut board = GameBoardDefinition::new("mat.png");
        board.zone_placements.push(BoardZonePlacement::new("gone", 0.5, 0.5));
        game.game_boards.push(board);
        let problems = find_problems(&game);
        assert_eq!(problems.len(), 2);
        assert!(problems.iter().all(|problem| problem.severity == Severity::Error));
        assert!(problems.iter().any(|problem| problem.page == ProblemPage::Zones));
        assert!(problems.iter().any(|problem| problem.page == ProblemPage::Boards));
    }

    #[test]
    fn a_scenario_zone_placement_needs_its_own_zone() {
        let mut game = game();
        let mut scenario = gametable_core::models::Scenario::new("s", "Scenario");
        scenario.zone_placements.push(ScenarioZonePlacement::new("villain", 0.5, 0.5));
        game.scenarios.push(scenario);
        let problems = find_problems(&game);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].page, ProblemPage::Scenarios);
    }

    #[test]
    fn dice_with_unreadable_faces_and_cards_with_missing_dice_are_warnings() {
        let mut game = game();
        game.custom_dice.push(CustomDie {
            id: "d1".into(),
            name: "Die".into(),
            faces_text: "1Z".into(),
            ..CustomDie::default()
        });
        let mut card = CardDefinition::new("c1", "Card");
        card.dice = vec!["gone".into()];
        game.cards_mut().push(card);
        let problems = find_problems(&game);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().all(|problem| problem.severity == Severity::Warning));
    }

    #[test]
    fn errors_come_before_warnings() {
        let mut game = game();
        game.tokens.push(gametable_core::models::TokenDefinition {
            id: "t".into(),
            name: String::new(),
            image_path: None,
        });
        game.zones.push(ZoneDefinition::new("deck", "Deck"));
        game.zones.push(ZoneDefinition::new("deck", "Again"));
        let problems = find_problems(&game);
        assert_eq!(problems.first().map(|problem| problem.severity), Some(Severity::Error));
        assert_eq!(problems.last().map(|problem| problem.severity), Some(Severity::Warning));
    }
}
