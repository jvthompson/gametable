//! Safe renames: when an id is changed in the editor (a zone's, a card's or a glyph's), whatever refers to the
//! old id is pointed at the new one, so nothing is left behind as an orphan. It runs once an edit
//! has settled, by comparing the game before the edit with the game after it, so ids typed one
//! letter at a time never leave references in between.
//!
//! Only ids that are unambiguous are followed: a renamed id must have been unique before and be
//! unique after, and neither may be blank. Anything else is left for the Problems page to report.

use gametable_core::models::{CardDefinition, DeckEntry, GameDefinition};

/// How many references each kind of rename updated.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenameReport {
    pub zone_references: usize,
    pub card_references: usize,
    /// Entries on die faces that name a renamed glyph.
    pub glyph_references: usize,
    /// Cards whose extra-data value moved to a renamed field's new key.
    pub field_references: usize,
}

impl RenameReport {
    pub fn is_empty(&self) -> bool {
        self.zone_references == 0
            && self.card_references == 0
            && self.glyph_references == 0
            && self.field_references == 0
    }

    /// The toast text, e.g. "Updated 3 references to renamed zones."
    pub fn message(&self) -> String {
        let total = self.zone_references + self.card_references + self.glyph_references + self.field_references;
        let mut kinds = Vec::new();
        if self.zone_references > 0 {
            kinds.push("zones");
        }
        if self.card_references > 0 {
            kinds.push("cards");
        }
        if self.glyph_references > 0 {
            kinds.push("glyphs");
        }
        if self.field_references > 0 {
            kinds.push("fields");
        }
        let kinds = match kinds.as_slice() {
            [only] => (*only).to_string(),
            [first, second] => format!("{first} and {second}"),
            [first, second, third] => format!("{first}, {second} and {third}"),
            [first, second, third, fourth] => format!("{first}, {second}, {third} and {fourth}"),
            _ => String::new(),
        };
        let references = if total == 1 { "reference" } else { "references" };
        format!("Updated {total} {references} to renamed {kinds}.")
    }
}

/// `faces_text` with entries that name `old` pointed at `new`. Entries are comma separated, each
/// an optional `^` (cost), sign and amount (a number or X) followed by the glyph id. Returns the
/// new text and how many entries changed.
fn rename_glyph_in_faces(faces_text: &str, old: &str, new: &str) -> (String, usize) {
    let mut changed = 0;
    let rewritten: Vec<String> = faces_text
        .split(',')
        .map(|entry| {
            let leading = entry.len() - entry.trim_start().len();
            let body = entry.trim();
            let mut prefix_length = 0;
            let characters: Vec<char> = body.chars().collect();
            let mut position = 0;
            if characters.get(position) == Some(&'^') {
                position += 1;
            }
            if matches!(characters.get(position), Some('+') | Some('-')) {
                position += 1;
            }
            let amount_start = position;
            while characters.get(position).is_some_and(char::is_ascii_digit) {
                position += 1;
            }
            // An X amount, unless the glyph's own id starts with that X.
            let rest_after_digits: String = characters[position..].iter().collect();
            if position == amount_start && characters.get(position) == Some(&'X') && rest_after_digits != old {
                position += 1;
            }
            prefix_length += characters[..position].iter().map(|character| character.len_utf8()).sum::<usize>();
            if &body[prefix_length..] == old {
                changed += 1;
                format!("{}{}{}{}", &entry[..leading], &body[..prefix_length], new, &entry[leading + body.len()..])
            } else {
                entry.to_string()
            }
        })
        .collect();
    (rewritten.join(","), changed)
}

/// An id that moved from `old` to `new` and can be followed.
fn renamed_ids<'a>(before_ids: &[&'a str], after_ids: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    if before_ids.len() != after_ids.len() {
        return Vec::new();
    }
    let count = |ids: &[&str], wanted: &str| ids.iter().filter(|id| **id == wanted).count();
    before_ids
        .iter()
        .zip(after_ids)
        .filter(|(old, new)| old != new)
        .filter(|(old, new)| {
            !old.is_empty() && !new.is_empty() && count(before_ids, old) == 1 && count(after_ids, new) == 1
        })
        // The old id must not be in use by another item now.
        .filter(|(old, _)| count(after_ids, old) == 0)
        .map(|(old, new)| (*old, *new))
        .collect()
}

fn rename_in_entries(entries: &mut [DeckEntry], old: &str, new: &str) -> usize {
    let mut updated = 0;
    for entry in entries.iter_mut().filter(|entry| entry.definition_id == old) {
        entry.definition_id = new.to_string();
        updated += 1;
    }
    updated
}

/// Points references at the ids that `after` renamed relative to `before`. Returns how many
/// references were updated.
pub fn update_references_to_renamed_ids(before: &GameDefinition, after: &mut GameDefinition) -> RenameReport {
    let mut report = RenameReport::default();

    // Game zones: boards place them by id.
    let before_zone_ids: Vec<&str> = before.zones.iter().map(|zone| zone.id.as_str()).collect();
    let after_zone_ids: Vec<String> = after.zones.iter().map(|zone| zone.id.clone()).collect();
    let after_zone_refs: Vec<&str> = after_zone_ids.iter().map(String::as_str).collect();
    let renamed_zones: Vec<(String, String)> = renamed_ids(&before_zone_ids, &after_zone_refs)
        .into_iter()
        .map(|(old, new)| (old.to_string(), new.to_string()))
        .collect();
    for (old, new) in &renamed_zones {
        for board in &mut after.game_boards {
            for placement in board.zone_placements.iter_mut().filter(|placement| placement.zone_id == *old) {
                placement.zone_id = new.clone();
                report.zone_references += 1;
            }
        }
    }

    // Each scenario's own zones: its placements, and boards that place its zones.
    let mut scenario_renames: Vec<(String, String)> = Vec::new();
    for scenario in &mut after.scenarios {
        let Some(earlier) = before.scenarios.iter().find(|candidate| candidate.id == scenario.id) else { continue };
        let before_ids: Vec<&str> = earlier.zones.iter().map(|zone| zone.id.as_str()).collect();
        let after_ids: Vec<String> = scenario.zones.iter().map(|zone| zone.id.clone()).collect();
        let after_refs: Vec<&str> = after_ids.iter().map(String::as_str).collect();
        for (old, new) in renamed_ids(&before_ids, &after_refs) {
            for placement in scenario.zone_placements.iter_mut().filter(|placement| placement.zone_id == old) {
                placement.zone_id = new.to_string();
                report.zone_references += 1;
            }
            scenario_renames.push((old.to_string(), new.to_string()));
        }
    }
    for (old, new) in &scenario_renames {
        for board in &mut after.game_boards {
            for placement in board.zone_placements.iter_mut().filter(|placement| placement.zone_id == *old) {
                placement.zone_id = new.clone();
                report.zone_references += 1;
            }
        }
    }

    // Cards: scenarios place them, decks list them, zones start with them.
    let before_card_ids: Vec<&str> = before.cards().iter().map(|card| card.id.as_str()).collect();
    let after_card_ids: Vec<String> = after.cards().iter().map(|card| card.id.clone()).collect();
    let after_card_refs: Vec<&str> = after_card_ids.iter().map(String::as_str).collect();
    let renamed_cards: Vec<(String, String)> = renamed_ids(&before_card_ids, &after_card_refs)
        .into_iter()
        .map(|(old, new)| (old.to_string(), new.to_string()))
        .collect();
    for (old, new) in &renamed_cards {
        for zone in &mut after.zones {
            report.card_references += rename_in_entries(&mut zone.entries, old, new);
        }
        for scenario in &mut after.scenarios {
            for placement in scenario.placements.iter_mut().filter(|placement| placement.definition_id == *old) {
                placement.definition_id = new.clone();
                report.card_references += 1;
            }
            for deck in &mut scenario.decks {
                report.card_references += rename_in_entries(&mut deck.entries, old, new);
            }
            for zone in &mut scenario.zones {
                report.card_references += rename_in_entries(&mut zone.entries, old, new);
            }
        }
    }

    // Glyphs: custom dice name them in their faces.
    let before_glyph_ids: Vec<&str> = before.custom_glyphs.iter().map(|glyph| glyph.glyph_id.as_str()).collect();
    let after_glyph_ids: Vec<String> = after.custom_glyphs.iter().map(|glyph| glyph.glyph_id.clone()).collect();
    let after_glyph_refs: Vec<&str> = after_glyph_ids.iter().map(String::as_str).collect();
    let renamed_glyphs: Vec<(String, String)> = renamed_ids(&before_glyph_ids, &after_glyph_refs)
        .into_iter()
        .map(|(old, new)| (old.to_string(), new.to_string()))
        .collect();
    for (old, new) in &renamed_glyphs {
        for die in &mut after.custom_dice {
            let (rewritten, changed) = rename_glyph_in_faces(&die.faces_text, old, new);
            if changed > 0 {
                die.faces_text = rewritten;
                report.glyph_references += changed;
            }
        }
    }

    // Card fields: each card's extra data is keyed by the field's key.
    let before_field_keys: Vec<&str> = before.field_schema.iter().map(|field| field.key.as_str()).collect();
    let after_field_keys: Vec<String> = after.field_schema.iter().map(|field| field.key.clone()).collect();
    let after_field_refs: Vec<&str> = after_field_keys.iter().map(String::as_str).collect();
    let renamed_fields: Vec<(String, String)> = renamed_ids(&before_field_keys, &after_field_refs)
        .into_iter()
        .map(|(old, new)| (old.to_string(), new.to_string()))
        .collect();
    for (old, new) in &renamed_fields {
        // A card that already has a value under the new key keeps it.
        let uses_old_key = |card: &CardDefinition| card.extra_fields.contains_key(old);
        after.cards_mut().edit_where(uses_old_key, |card| {
            if let Some(value) = card.extra_fields.remove(old) {
                if !card.extra_fields.contains_key(new) {
                    card.extra_fields.insert(new.clone(), value);
                }
                card.extra_fields.sort_keys();
                report.field_references += 1;
            }
        });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::{
        BoardZonePlacement, CardDefinition, GameBoardDefinition, Scenario, ScenarioPlacement, ZoneDefinition,
    };

    fn game_with_a_placed_zone() -> GameDefinition {
        let mut game = GameDefinition::new("game", "Game");
        game.zones.push(ZoneDefinition::new("deck", "Deck"));
        let mut board = GameBoardDefinition::new("mat.png");
        board.zone_placements.push(BoardZonePlacement::new("deck", 0.5, 0.5));
        game.game_boards.push(board);
        game
    }

    #[test]
    fn renaming_a_zone_moves_its_board_placements() {
        let before = game_with_a_placed_zone();
        let mut after = before.clone();
        after.zones[0].id = "draw_pile".to_string();
        let report = update_references_to_renamed_ids(&before, &mut after);
        assert_eq!(report.zone_references, 1);
        assert_eq!(after.game_boards[0].zone_placements[0].zone_id, "draw_pile");
    }

    #[test]
    fn an_id_that_collides_with_another_zone_is_left_alone() {
        let mut before = game_with_a_placed_zone();
        before.zones.push(ZoneDefinition::new("discard", "Discard"));
        let mut after = before.clone();
        after.zones[0].id = "discard".to_string();
        let report = update_references_to_renamed_ids(&before, &mut after);
        assert!(report.is_empty());
        assert_eq!(after.game_boards[0].zone_placements[0].zone_id, "deck");
    }

    #[test]
    fn a_blank_id_is_not_followed() {
        let before = game_with_a_placed_zone();
        let mut after = before.clone();
        after.zones[0].id.clear();
        assert!(update_references_to_renamed_ids(&before, &mut after).is_empty());
    }

    #[test]
    fn renaming_a_scenario_zone_moves_its_placements() {
        let mut before = GameDefinition::new("game", "Game");
        let mut scenario = Scenario::new("s", "Scenario");
        scenario.zones.push(ZoneDefinition::new("villain", "Villain"));
        scenario.zone_placements.push(gametable_core::models::ScenarioZonePlacement::new("villain", 0.5, 0.5));
        before.scenarios.push(scenario);
        let mut after = before.clone();
        after.scenarios[0].zones[0].id = "boss".to_string();
        let report = update_references_to_renamed_ids(&before, &mut after);
        assert_eq!(report.zone_references, 1);
        assert_eq!(after.scenarios[0].zone_placements[0].zone_id, "boss");
    }

    #[test]
    fn renaming_a_card_moves_scenario_placements_and_zone_entries() {
        let mut before = GameDefinition::new("game", "Game");
        before.cards_mut().push(CardDefinition::new("card_a", "Card"));
        let mut scenario = Scenario::new("s", "Scenario");
        scenario.placements.push(ScenarioPlacement::new("card_a", 0.5, 0.5));
        before.scenarios.push(scenario);
        let mut zone = ZoneDefinition::new("deck", "Deck");
        zone.entries.push(DeckEntry::new("card_a", 2));
        before.zones.push(zone);
        let mut after = before.clone();
        after.cards_mut()[0].id = "card_b".to_string();
        let report = update_references_to_renamed_ids(&before, &mut after);
        assert_eq!(report.card_references, 2);
        assert_eq!(after.scenarios[0].placements[0].definition_id, "card_b");
        assert_eq!(after.zones[0].entries[0].definition_id, "card_b");
    }

    #[test]
    fn a_card_id_that_was_already_duplicated_is_not_followed() {
        let mut before = GameDefinition::new("game", "Game");
        before.cards_mut().push(CardDefinition::new("same", "One"));
        before.cards_mut().push(CardDefinition::new("same", "Two"));
        let mut scenario = Scenario::new("s", "Scenario");
        scenario.placements.push(ScenarioPlacement::new("same", 0.5, 0.5));
        before.scenarios.push(scenario);
        let mut after = before.clone();
        after.cards_mut()[0].id = "different".to_string();
        assert!(update_references_to_renamed_ids(&before, &mut after).is_empty());
    }

    #[test]
    fn the_message_names_what_was_updated() {
        let report = RenameReport { zone_references: 3, ..RenameReport::default() };
        assert_eq!(report.message(), "Updated 3 references to renamed zones.");
        let both = RenameReport { zone_references: 1, card_references: 2, ..RenameReport::default() };
        assert_eq!(both.message(), "Updated 3 references to renamed zones and cards.");
    }

    #[test]
    fn renaming_a_field_moves_the_values_cards_hold_under_its_key() {
        use gametable_core::json::JsonValue;
        use gametable_core::models::{FieldDefinition, FieldKind};
        let mut with_value = CardDefinition::new("a", "A");
        with_value.extra_fields.insert("cost", JsonValue::String("3".to_string()));
        let without = CardDefinition::new("b", "B");
        let mut both = CardDefinition::new("c", "C");
        both.extra_fields.insert("cost", JsonValue::String("old".to_string()));
        both.extra_fields.insert("price", JsonValue::String("kept".to_string()));
        let mut before = GameDefinition::new("g", "G").with_cards(vec![with_value, without, both]);
        before.field_schema.push(FieldDefinition::new("cost", FieldKind::Integer));

        let mut after = before.clone();
        after.field_schema[0].key = "price".to_string();
        let report = update_references_to_renamed_ids(&before, &mut after);
        assert_eq!(report.field_references, 2);
        assert_eq!(after.cards()[0].extra_fields.get("price").and_then(JsonValue::as_str), Some("3"));
        assert!(after.cards()[0].extra_fields.get("cost").is_none());
        assert_eq!(
            after.cards()[2].extra_fields.get("price").and_then(JsonValue::as_str),
            Some("kept"),
            "an existing value is kept"
        );
        assert!(report.message().contains("fields"));
        // The card that had no value is still shared with the original game.
        assert!(std::sync::Arc::ptr_eq(&before.cards().shared()[1], &after.cards().shared()[1]));
    }

    #[test]
    fn renaming_a_glyph_rewrites_the_die_faces_that_use_it() {
        let mut before = GameDefinition::new("game", "Game");
        before.custom_glyphs.push(gametable_core::models::CustomGlyph {
            glyph_id: "S".into(),
            name: "Sword".into(),
            image_path: None,
            colorable: false,
        });
        before.custom_dice.push(gametable_core::models::CustomDie {
            id: "d".into(),
            name: "Die".into(),
            faces_text: "1S, +2S, ^1S, X S, S, 0, 3SS".into(),
            ..gametable_core::models::CustomDie::default()
        });
        let mut after = before.clone();
        after.custom_glyphs[0].glyph_id = "Sw".to_string();
        let report = update_references_to_renamed_ids(&before, &mut after);
        // "X S" has a space inside, "3SS" is a different glyph: both are left alone.
        assert_eq!(after.custom_dice[0].faces_text, "1Sw, +2Sw, ^1Sw, X S, Sw, 0, 3SS");
        assert_eq!(report.glyph_references, 4);
        assert!(report.message().contains("glyphs"));
    }
}
