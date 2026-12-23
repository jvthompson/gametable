//! The Problems page: things in the game definition that will misbehave in play, found by
//! looking at the data. Nothing here reads files, so it is cheap enough to run after every edit.

use std::collections::{HashMap, HashSet};

use gametable_core::models::{FieldKind, GameDefinition, UNIQUE_CARD_BACK_ID, glyph_id_problem};
use gametable_core::tag_match::parse_tag_entry;

use crate::data::file_system::join_path;
use crate::data::gamedef_ops::{cards_outside_sets, duplicate_id_groups};
use crate::data::image_resolver::resolve_bare_image_path;
use crate::screens::gamedef::fields_tab::kind_label;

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
    Fields,
    Sets,
    Tags,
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
            ProblemPage::Fields => "Go to Fields",
            ProblemPage::Sets => "Go to Sets",
            ProblemPage::Tags => "Go to Tags",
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

/// `one` for a count of 1, otherwise `many` (a verb that has to agree with the count).
fn agree<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("{count} {one}") } else { format!("{count} {many}") }
}

/// What the declared card fields and the cards' values say about each other: keys that clash, values that
/// don't fit their kind, declared fields no card uses, and (once a game declares any field) values under keys
/// that are not declared.
fn find_field_problems(game: &GameDefinition, found: &mut Vec<Problem>) {
    let schema = &game.field_schema;
    if schema.is_empty() {
        return;
    }
    let mut seen_keys = HashSet::new();
    for field in schema {
        let lowered = field.key.trim().to_lowercase();
        if lowered.is_empty() {
            found.push(problem(
                Severity::Error,
                ProblemPage::Fields,
                format!("The field \"{}\" has no key.", field.label),
            ));
        } else if !seen_keys.insert(lowered) {
            found.push(problem(
                Severity::Error,
                ProblemPage::Fields,
                format!("More than one field uses the key \"{}\".", field.key),
            ));
        }
        if field.kind == FieldKind::Choice && field.choices.is_empty() {
            found.push(problem(
                Severity::Warning,
                ProblemPage::Fields,
                format!("The field \"{}\" is a list of choices but has none.", field.label),
            ));
        }
    }
    let mut values_in_use = vec![0usize; schema.len()];
    let mut misfits = vec![0usize; schema.len()];
    let mut undeclared: HashSet<&str> = HashSet::new();
    for card in game.cards().iter() {
        for key in card.extra_fields.keys() {
            if !schema.iter().any(|field| field.key.eq_ignore_ascii_case(key)) {
                undeclared.insert(key.as_str());
            }
        }
        for (position, field) in schema.iter().enumerate() {
            match field.value_of(card) {
                None => {}
                Some(Ok(_)) => values_in_use[position] += 1,
                Some(Err(_)) => {
                    values_in_use[position] += 1;
                    misfits[position] += 1;
                }
            }
        }
    }
    for (position, field) in schema.iter().enumerate() {
        if misfits[position] > 0 {
            found.push(problem(
                Severity::Warning,
                ProblemPage::Fields,
                format!(
                    "{} the field \"{}\" ({}).",
                    plural(misfits[position], "card has a value that doesn't fit", "cards have values that don't fit"),
                    field.label,
                    kind_label(field.kind).to_lowercase()
                ),
            ));
        } else if values_in_use[position] == 0 && !game.cards().is_empty() {
            found.push(problem(
                Severity::Warning,
                ProblemPage::Fields,
                format!("No card has a value for the field \"{}\".", field.label),
            ));
        }
    }
    if !undeclared.is_empty() {
        let mut names: Vec<&str> = undeclared.iter().copied().collect();
        names.sort_unstable();
        let shown: Vec<&str> = names.iter().copied().take(4).collect();
        let more =
            if names.len() > shown.len() { format!(" and {} more", names.len() - shown.len()) } else { String::new() };
        found.push(problem(
            Severity::Warning,
            ProblemPage::Fields,
            format!(
                "{} on cards {} not declared as {}: {}{more} (Fields > Find fields on the cards).",
                plural(names.len(), "key", "keys"),
                agree(names.len(), "is", "are"),
                agree(names.len(), "a field", "fields"),
                shown.join(", ")
            ),
        ));
    }
}

/// Card tags that no tag group lists. Such a tag still works, but it is not one of the group's tags (so it
/// is not in the filters) and it is saved as text, not as the tag's id. Only for games that have tag groups.
fn find_tag_problems(game: &GameDefinition, found: &mut Vec<Problem>) {
    if game.tag_groups.is_empty() {
        return;
    }
    let tags_by_group_name: HashMap<&str, HashSet<&str>> = game
        .tag_groups
        .iter()
        .map(|group| (group.name.as_str(), group.tags.iter().map(String::as_str).collect()))
        .collect();
    let any_group_lists = |tag: &str| tags_by_group_name.values().any(|tags| tags.contains(tag));
    let mut unknown: Vec<&str> = Vec::new();
    let mut cards_with_unknown = 0;
    for card in game.cards().iter() {
        let mut has_unknown = false;
        for entry in &card.types {
            let (group, tag) = parse_tag_entry(entry);
            let listed = match group {
                Some(group) => tags_by_group_name.get(group).is_some_and(|tags| tags.contains(tag)),
                None => any_group_lists(tag),
            };
            if !listed {
                has_unknown = true;
                if !unknown.contains(&entry.as_str()) && unknown.len() < 4 {
                    unknown.push(entry.as_str());
                }
            }
        }
        cards_with_unknown += usize::from(has_unknown);
    }
    if cards_with_unknown > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Tags,
            format!(
                "{} a tag that no tag group lists (for example {}).",
                plural(cards_with_unknown, "card has", "cards have"),
                unknown.join(", ")
            ),
        ));
    }
}

/// An image an import could not download: its file name, its address and why.
pub type DownloadFailure = (String, String, String);

/// Problems for the images an import could not download: one line per reason, naming the first file.
/// `failures` is (file name, address, reason).
pub fn download_failure_problems(failures: &[DownloadFailure]) -> Vec<Problem> {
    let mut by_reason: Vec<(&str, Vec<&DownloadFailure>)> = Vec::new();
    for failure in failures {
        match by_reason.iter_mut().find(|(reason, _)| *reason == failure.2) {
            Some((_, group)) => group.push(failure),
            None => by_reason.push((failure.2.as_str(), vec![failure])),
        }
    }
    by_reason
        .into_iter()
        .map(|(reason, group)| {
            let first = group[0];
            problem(
                Severity::Warning,
                ProblemPage::Cards,
                format!(
                    "{} could not be downloaded: {reason} (for example {} from {}).",
                    plural(group.len(), "card image", "card images"),
                    first.0,
                    first.1
                ),
            )
        })
        .collect()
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

    // Scenario ids: "Load Scenario" and the saved files go by them.
    let mut seen_scenario_ids = HashSet::new();
    let mut reported_scenario_ids = HashSet::new();
    for scenario in &game.scenarios {
        if !seen_scenario_ids.insert(scenario.id.as_str()) && reported_scenario_ids.insert(scenario.id.as_str()) {
            found.push(problem(
                Severity::Warning,
                ProblemPage::Scenarios,
                format!(
                    "More than one scenario has the ID \"{}\", so only one of them can be told apart when loading.",
                    scenario.id
                ),
            ));
        }
    }

    // Sets: the cards of a set, its folder of art and its cards file all go by the set's ID.
    let mut seen_set_ids = HashSet::new();
    let mut reported_set_ids = HashSet::new();
    for set in &game.sets {
        if !seen_set_ids.insert(set.id.as_str()) && reported_set_ids.insert(set.id.as_str()) {
            found.push(problem(
                Severity::Error,
                ProblemPage::Sets,
                format!("More than one set has the ID \"{}\", so its cards would be saved into each of them.", set.id),
            ));
        }
        if let Some(character) = set.id.chars().find(|character| "<>:\"/\\|?*".contains(*character)) {
            found.push(problem(
                Severity::Warning,
                ProblemPage::Sets,
                format!(
                    "The set \"{}\" has an ID with \"{character}\" in it, which a folder name can't have, so its art and cards file can't be kept under that name.",
                    set.name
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
            format!(
                "{} in no set, so {} won't be saved.",
                plural(outside, "card is", "cards are"),
                if outside == 1 { "it" } else { "they" }
            ),
        ));
    }
    let duplicate_groups = duplicate_id_groups(game.cards()).len();
    if duplicate_groups > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Cards,
            format!(
                "{} {} a card ID with another card (File > Check for Duplicate Card IDs).",
                plural(duplicate_groups, "group of cards", "groups of cards"),
                agree(duplicate_groups, "shares", "share")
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
            format!(
                "{} {} a card back that no longer exists.",
                plural(missing_backs, "card", "cards"),
                agree(missing_backs, "picks", "pick")
            ),
        ));
    }
    let die_ids: HashSet<&str> = game.custom_dice.iter().map(|die| die.id.as_str()).collect();
    let missing_dice =
        game.cards().iter().filter(|card| card.dice.iter().any(|id| !die_ids.contains(id.as_str()))).count();
    if missing_dice > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Cards,
            format!(
                "{} {} with a die that no longer exists.",
                plural(missing_dice, "card", "cards"),
                agree(missing_dice, "comes", "come")
            ),
        ));
    }

    find_field_problems(game, &mut found);
    find_tag_problems(game, &mut found);

    // Tokens.
    let unnamed = game.tokens.iter().filter(|token| token.display_name().trim().is_empty()).count();
    if unnamed > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Tokens,
            format!("{} {} no name.", plural(unnamed, "token", "tokens"), agree(unnamed, "has", "have")),
        ));
    }
    // Tokens that share a name and type but have different images are variants (the same character with
    // different art), which is fine; only an exact repeat, image included, is worth a warning.
    let mut seen_tokens = HashSet::new();
    let mut duplicate_tokens = HashSet::new();
    for token in &game.tokens {
        let name = token.display_name().trim();
        let identity = (
            name.to_lowercase(),
            token.token_type().map(str::to_lowercase),
            token.image_path.as_deref().map(str::to_lowercase),
        );
        if !name.is_empty() && !seen_tokens.insert(identity) {
            duplicate_tokens.insert(name.to_string());
        }
    }
    if !duplicate_tokens.is_empty() {
        found.push(problem(
            Severity::Warning,
            ProblemPage::Tokens,
            format!(
                "{} the same name, type and image as another token. (Tokens with different images can share a name.)",
                if duplicate_tokens.len() == 1 {
                    "1 token has".to_string()
                } else {
                    format!("{} tokens have", duplicate_tokens.len())
                }
            ),
        ));
    }

    // Card backs without an image.
    let backs_without_image = game.card_backs.iter().filter(|back| back.image_path.is_none()).count();
    if backs_without_image > 0 {
        found.push(problem(
            Severity::Warning,
            ProblemPage::CardBacks,
            format!(
                "{} {} no image.",
                plural(backs_without_image, "card back", "card backs"),
                agree(backs_without_image, "has", "have")
            ),
        ));
    }

    // Errors first, otherwise in the order found.
    found.sort_by_key(|problem| problem.severity == Severity::Warning);
    found
}

/// Image files the game names that are not in its folder. This reads the disk, so it runs when
/// asked (the Problems page's button), not after every edit. `exists` says whether a path is a file.
pub fn find_missing_image_files(
    folder_path: &str,
    game: &GameDefinition,
    exists: impl Fn(&str) -> bool,
) -> Vec<Problem> {
    let mut found = Vec::new();
    let mut report = |page: ProblemPage, missing: Vec<String>, what: &str| {
        if let Some(first) = missing.first() {
            let count = missing.len();
            let (noun, verb) = if count == 1 { (what.to_string(), "is") } else { (format!("{what}s"), "are") };
            let message = format!("{count} {noun} {verb} missing from the game folder (for example {first}).");
            found.push(problem(Severity::Warning, page, message));
        }
    };
    let missing_cards: Vec<String> = game
        .cards()
        .iter()
        .filter_map(|card| {
            let bare = card.image_path.as_deref()?;
            let path = resolve_bare_image_path(folder_path, bare, card.set_id.as_deref());
            (!exists(&path)).then(|| bare.to_string())
        })
        .collect();
    report(ProblemPage::Cards, missing_cards, "card image");
    let missing_backs: Vec<String> = game
        .card_backs
        .iter()
        .filter_map(|back| {
            let bare = back.image_path.as_deref()?;
            (!exists(&resolve_bare_image_path(folder_path, bare, None))).then(|| bare.to_string())
        })
        .collect();
    report(ProblemPage::CardBacks, missing_backs, "card back image");
    let in_folder = |subfolder: &str, name: &str| !exists(&join_path(&[folder_path, subfolder, name]));
    let missing_boards: Vec<String> = game
        .game_boards
        .iter()
        .filter(|board| in_folder("_playmats", &board.image_path))
        .map(|board| board.image_path.clone())
        .collect();
    report(ProblemPage::Boards, missing_boards, "board image");
    let missing_tokens: Vec<String> = game
        .tokens
        .iter()
        .filter_map(|token| token.image_path.as_deref())
        .filter(|name| in_folder("_tokens", name))
        .map(str::to_string)
        .collect();
    let mut missing_tokens = missing_tokens;
    for scenario in &game.scenarios {
        for placement in &scenario.token_placements {
            if in_folder("_tokens", &placement.image_path) && !missing_tokens.contains(&placement.image_path) {
                missing_tokens.push(placement.image_path.clone());
            }
        }
    }
    report(ProblemPage::Tokens, missing_tokens, "token image");
    let missing_glyphs: Vec<String> = game
        .custom_glyphs
        .iter()
        .filter_map(|glyph| glyph.image_path.as_deref())
        .filter(|name| in_folder("_glyphs", name))
        .map(str::to_string)
        .collect();
    report(ProblemPage::CustomDice, missing_glyphs, "glyph image");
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

    fn card_with(id: &str, extra: &[(&str, &str)]) -> CardDefinition {
        let mut card = CardDefinition::new(id, id);
        for (key, value) in extra {
            card.extra_fields.insert(*key, gametable_core::json::JsonValue::String((*value).to_string()));
        }
        card.set_id = Some("set".to_string());
        card
    }

    #[test]
    fn a_game_without_declared_fields_is_not_nagged_about_its_extra_data() {
        let game = game().with_cards(vec![card_with("a", &[("cost", "x")])]);
        assert!(find_problems(&game).iter().all(|problem| problem.page != ProblemPage::Fields));
    }

    #[test]
    fn declared_fields_are_checked_against_the_cards() {
        use gametable_core::models::{FieldDefinition, FieldKind};
        let mut game = game().with_cards(vec![
            card_with("a", &[("cost", "3"), ("rarity", "common")]),
            card_with("b", &[("cost", "three")]),
            card_with("c", &[("cost", "1")]),
        ]);
        game.field_schema = vec![
            FieldDefinition::new("cost", FieldKind::Integer),
            FieldDefinition::new("power", FieldKind::Integer),
            FieldDefinition::new("Cost", FieldKind::Text),
        ];
        let messages: Vec<String> = find_problems(&game)
            .into_iter()
            .filter(|problem| problem.page == ProblemPage::Fields)
            .map(|problem| problem.message)
            .collect();
        assert!(messages.iter().any(|message| message.contains("More than one field uses the key")), "{messages:?}");
        assert!(
            messages.iter().any(|message| message.starts_with("1 card has a value that doesn't fit")),
            "{messages:?}"
        );
        assert!(messages.iter().any(|message| message.contains("No card has a value for the field")), "{messages:?}");
        assert!(
            messages.iter().any(|message| message.contains("1 key on cards is not declared as a field")),
            "{messages:?}"
        );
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
    fn tokens_sharing_a_name_are_only_a_problem_when_the_image_is_the_same_too() {
        let token = |id: &str, name: &str, image: Option<&str>| gametable_core::models::TokenDefinition {
            id: id.into(),
            name: name.into(),
            image_path: image.map(str::to_string),
        };
        let mut game = game();
        game.tokens = vec![
            token("a", "Shield|Token", Some("shield_1.png")),
            token("b", "Shield|Token", Some("shield_2.png")),
            token("c", "shield|token", Some("shield_3.png")),
        ];
        assert!(
            find_problems(&game).iter().all(|problem| !problem.message.contains("same name")),
            "art variants are fine"
        );

        game.tokens.push(token("d", "Shield|Token", Some("SHIELD_2.png")));
        let problems = find_problems(&game);
        let repeated: Vec<_> = problems.iter().filter(|problem| problem.message.contains("same name")).collect();
        assert_eq!(repeated.len(), 1);
        assert!(
            repeated[0].message.starts_with("1 token has the same name, type and image"),
            "{}",
            repeated[0].message
        );
    }

    #[test]
    fn sets_and_scenarios_that_share_an_id_are_reported() {
        use gametable_core::models::{GameSet, Scenario};
        let mut game = game();
        game.sets = vec![
            GameSet { id: "a".into(), name: "A".into(), ..GameSet::default() },
            GameSet { id: "a".into(), name: "A again".into(), ..GameSet::default() },
            GameSet { id: "x/y".into(), name: "Slashed".into(), ..GameSet::default() },
        ];
        game.scenarios = vec![Scenario::new("s", "One"), Scenario::new("s", "Two")];
        let problems = find_problems(&game);
        let on =
            |page: ProblemPage| -> Vec<&Problem> { problems.iter().filter(|problem| problem.page == page).collect() };
        let sets = on(ProblemPage::Sets);
        assert_eq!(sets.len(), 2, "{sets:?}");
        assert!(sets[0].severity == Severity::Error && sets[0].message.contains("More than one set has the ID \"a\""));
        assert!(sets[1].message.contains("\"/\" in it") && sets[1].message.contains("Slashed"), "{}", sets[1].message);
        let scenarios = on(ProblemPage::Scenarios);
        assert_eq!(scenarios.len(), 1);
        assert!(scenarios[0].message.contains("More than one scenario has the ID \"s\""));
    }

    #[test]
    fn tags_no_group_lists_are_reported_only_for_games_with_tag_groups() {
        use gametable_core::models::TagGroup;
        let mut tagged = card_with("a", &[]);
        tagged.types = vec!["Rarity|Rare".into(), "Rarity|Gone".into(), "Cost|3".into(), "Rare".into()];
        let mut plain = card_with("b", &[]);
        plain.types = vec!["Rarity|Common".into()];
        let mut game = game().with_cards(vec![tagged, plain]);
        assert!(find_problems(&game).iter().all(|problem| problem.page != ProblemPage::Tags), "no groups, no check");

        game.tag_groups =
            vec![TagGroup { id: "r".into(), name: "Rarity".into(), tags: vec!["Rare".into(), "Common".into()] }];
        let problems = find_problems(&game);
        let tags: Vec<&Problem> = problems.iter().filter(|problem| problem.page == ProblemPage::Tags).collect();
        assert_eq!(tags.len(), 1);
        // Only the first card has tags nobody lists: Rarity|Gone and Cost|3 (the bare "Rare" matches a group's tag).
        assert_eq!(tags[0].message, "1 card has a tag that no tag group lists (for example Rarity|Gone, Cost|3).");
    }

    #[test]
    fn images_an_import_could_not_download_are_grouped_by_reason() {
        let failures = vec![
            ("a.png".to_string(), "https://x.test/a.png".to_string(), "HTTP 404".to_string()),
            ("b.png".to_string(), "https://x.test/b.png".to_string(), "timed out".to_string()),
            ("c.png".to_string(), "https://x.test/c.png".to_string(), "HTTP 404".to_string()),
        ];
        let problems = download_failure_problems(&failures);
        assert_eq!(problems.len(), 2);
        assert_eq!(
            problems[0].message,
            "2 card images could not be downloaded: HTTP 404 (for example a.png from https://x.test/a.png)."
        );
        assert!(problems[1].message.starts_with("1 card image could not be downloaded: timed out"));
        assert!(
            problems.iter().all(|problem| problem.page == ProblemPage::Cards && problem.severity == Severity::Warning)
        );
        assert!(download_failure_problems(&[]).is_empty());
    }

    #[test]
    fn a_scenarios_token_images_are_looked_for_in_the_tokens_folder() {
        use gametable_core::models::{Scenario, ScenarioTokenPlacement};
        let mut scenario = Scenario::new("s", "One");
        scenario.token_placements = vec![
            ScenarioTokenPlacement::new("here.png", 0.0, 0.0),
            ScenarioTokenPlacement::new("gone.png", 0.0, 0.0),
            ScenarioTokenPlacement::new("gone.png", 1.0, 1.0),
        ];
        let mut game = game();
        game.scenarios = vec![scenario];
        let problems = find_missing_image_files("folder", &game, |path| path.ends_with("here.png"));
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].page, ProblemPage::Tokens);
        assert!(problems[0].message.starts_with("1 token image is missing"), "{}", problems[0].message);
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

    #[test]
    fn images_the_game_names_but_the_folder_lacks_are_reported_by_kind() {
        let mut game = game();
        let mut card = CardDefinition::new("c1", "Card");
        card.image_path = Some("here.png".into());
        let mut gone = CardDefinition::new("c2", "Other");
        gone.image_path = Some("gone.png".into());
        game.cards_mut().extend([card, gone]);
        game.game_boards.push(GameBoardDefinition::new("mat.png"));
        let problems = find_missing_image_files("F:/game", &game, |path| path.ends_with("here.png"));
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().any(
            |problem| problem.page == ProblemPage::Cards && problem.message.starts_with("1 card image is missing")
        ));
        assert!(problems.iter().any(|problem| problem.page == ProblemPage::Boards));
    }
}
