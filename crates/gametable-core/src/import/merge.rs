//! Bringing imported cards into a game that already has cards: matching them to existing cards, working
//! out what is new and what changed (a dry run the designer can review), and applying it.

use std::collections::{HashMap, HashSet};

use crate::json::JsonValue;
use crate::models::{CardDefinition, FieldDefinition, GameDefinition, GameSet, TagGroup};
use crate::tag_match::parse_tag_entry;

use super::build::{ImageJob, ImportOutput};
use super::mapping::MatchBy;

/// What to do with a source card that matches a card the game already has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExistingCards {
    #[default]
    Update,
    Leave,
}

/// One value of an existing card that the import would change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueChange {
    /// What changes: "Title", "Set", "Image", "Tags", or an extra field's key.
    pub what: String,
    pub before: String,
    pub after: String,
}

/// An existing card the import would change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardChange {
    /// The card's position in the game's list.
    pub index: usize,
    pub card_id: String,
    pub title: String,
    pub changes: Vec<ValueChange>,
}

/// What an import would do to a game: a dry run that changes nothing until [`ImportPlan::apply`].
#[derive(Debug, Default)]
pub struct ImportPlan {
    pub new_cards: Vec<CardDefinition>,
    pub changed_cards: Vec<CardChange>,
    /// The values the changed cards take, parallel to `changed_cards`.
    updated_cards: Vec<CardDefinition>,
    pub unchanged_count: usize,
    /// Cards in the imported sets that the source no longer has (nothing is deleted).
    pub missing_from_source: Vec<(String, String)>,
    pub new_sets: Vec<GameSet>,
    pub new_tag_groups: Vec<TagGroup>,
    /// Tags the existing groups would gain: (group name, tag).
    pub new_tags: Vec<(String, String)>,
    pub new_fields: Vec<FieldDefinition>,
    /// Images to fetch for the new and updated cards.
    pub image_jobs: Vec<ImageJob>,
}

impl ImportPlan {
    pub fn is_empty(&self) -> bool {
        self.new_cards.is_empty()
            && self.changed_cards.is_empty()
            && self.new_sets.is_empty()
            && self.new_tag_groups.is_empty()
            && self.new_tags.is_empty()
            && self.new_fields.is_empty()
    }

    /// "12 new, 340 changed, 3 missing from the source" - the headline of the dry run.
    pub fn summary(&self) -> String {
        let mut parts = vec![format!("{} new", self.new_cards.len()), format!("{} changed", self.changed_cards.len())];
        if self.unchanged_count > 0 {
            parts.push(format!("{} unchanged", self.unchanged_count));
        }
        if !self.missing_from_source.is_empty() {
            parts.push(format!("{} not in the source", self.missing_from_source.len()));
        }
        parts.join(", ")
    }

    /// Adds the new cards, sets, tag groups and fields to `game` and updates the changed cards. Cards the
    /// import does not touch stay shared with earlier copies of the game (undo steps).
    pub fn apply(&self, game: &mut GameDefinition) {
        for set in &self.new_sets {
            if !game.sets.iter().any(|known| known.id == set.id) {
                game.sets.push(set.clone());
            }
        }
        for group in &self.new_tag_groups {
            match game.tag_groups.iter_mut().find(|known| known.name == group.name) {
                Some(existing) => {
                    for tag in &group.tags {
                        if !existing.tags.contains(tag) {
                            existing.tags.push(tag.clone());
                        }
                    }
                }
                None => game.tag_groups.push(group.clone()),
            }
        }
        for (group_name, tag) in &self.new_tags {
            if let Some(group) = game.tag_groups.iter_mut().find(|known| &known.name == group_name)
                && !group.tags.contains(tag)
            {
                group.tags.push(tag.clone());
            }
        }
        for field in &self.new_fields {
            if !game.field_schema.iter().any(|known| known.key.eq_ignore_ascii_case(&field.key)) {
                game.field_schema.push(field.clone());
            }
        }
        for (change, updated) in self.changed_cards.iter().zip(&self.updated_cards) {
            if let Some(card) = game.cards_mut().get_mut(change.index) {
                *card = updated.clone();
            }
        }
        game.cards_mut().extend(self.new_cards.iter().cloned());
    }
}

fn match_key(card: &CardDefinition, match_by: MatchBy) -> String {
    match match_by {
        MatchBy::Id => card.id.clone(),
        MatchBy::TitleAndSet => {
            format!("{}\u{1f}{}", card.card_title.to_lowercase(), card.set_id.as_deref().unwrap_or(""))
        }
    }
}

/// Works out what importing `output` into `game` would do.
pub fn plan_import(
    game: &GameDefinition,
    output: &ImportOutput,
    match_by: MatchBy,
    existing: ExistingCards,
) -> ImportPlan {
    let mut plan = ImportPlan::default();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();
    for (index, card) in game.cards().iter().enumerate() {
        index_by_key.entry(match_key(card, match_by)).or_insert(index);
    }
    let imported_group_names: HashSet<&str> = output.tag_groups.iter().map(|group| group.name.as_str()).collect();
    let mut seen_keys: HashSet<String> = HashSet::new();
    let imported_set_ids: HashSet<&str> = output.sets.iter().map(|set| set.id.as_str()).collect();

    for imported in output.cards.iter() {
        let key = match_key(imported, match_by);
        seen_keys.insert(key.clone());
        let Some(&index) = index_by_key.get(&key) else {
            plan.new_cards.push(imported.clone());
            plan.image_jobs.extend(output.image_jobs.iter().filter(|job| job.card_id == imported.id).cloned());
            continue;
        };
        if existing == ExistingCards::Leave {
            plan.unchanged_count += 1;
            continue;
        }
        let current = &game.cards()[index];
        let (updated, changes) = update_card(current, imported, &imported_group_names);
        if changes.is_empty() {
            plan.unchanged_count += 1;
            continue;
        }
        // An image the card already has keeps its file name, so only a missing one is fetched.
        for job in output.image_jobs.iter().filter(|job| job.card_id == imported.id) {
            let mut job = job.clone();
            if let Some(path) = &current.image_path {
                job.file_name = path.clone();
            }
            if let Some(set_id) = &current.set_id {
                job.set_id = set_id.clone();
            }
            plan.image_jobs.push(job);
        }
        plan.changed_cards.push(CardChange {
            index,
            card_id: current.id.clone(),
            title: current.card_title.clone(),
            changes,
        });
        plan.updated_cards.push(updated);
    }
    for card in game.cards().iter() {
        let in_imported_set = card.set_id.as_deref().is_some_and(|set| imported_set_ids.contains(set));
        if in_imported_set && !seen_keys.contains(&match_key(card, match_by)) {
            plan.missing_from_source.push((card.id.clone(), card.card_title.clone()));
        }
    }
    for set in &output.sets {
        if !game.sets.iter().any(|known| known.id == set.id) {
            plan.new_sets.push(set.clone());
        }
    }
    for group in &output.tag_groups {
        match game.tag_groups.iter().find(|known| known.name == group.name) {
            None => plan.new_tag_groups.push(group.clone()),
            Some(known) => {
                for tag in group.tags.iter().filter(|tag| !known.tags.contains(tag)) {
                    plan.new_tags.push((group.name.clone(), tag.clone()));
                }
            }
        }
    }
    for field in &output.fields {
        if !game.field_schema.iter().any(|known| known.key.eq_ignore_ascii_case(&field.key)) {
            plan.new_fields.push(field.clone());
        }
    }
    plan
}

/// The existing card with the imported values laid over it, and what changed. Only what the import
/// provides is touched: tags of other groups, extra fields it doesn't fill, dice and so on stay.
fn update_card(
    current: &CardDefinition,
    imported: &CardDefinition,
    imported_groups: &HashSet<&str>,
) -> (CardDefinition, Vec<ValueChange>) {
    let mut updated = current.clone();
    let mut changes = Vec::new();
    let mut note =
        |what: &str, before: String, after: String| changes.push(ValueChange { what: what.to_string(), before, after });

    if updated.card_title != imported.card_title {
        note("Title", updated.card_title.clone(), imported.card_title.clone());
        updated.card_title = imported.card_title.clone();
    }
    if imported.set_id.is_some() && updated.set_id != imported.set_id {
        note("Set", updated.set_id.clone().unwrap_or_default(), imported.set_id.clone().unwrap_or_default());
        updated.set_id = imported.set_id.clone();
    }
    if updated.image_path.is_none() && imported.image_path.is_some() {
        note("Image", String::new(), imported.image_path.clone().unwrap_or_default());
        updated.image_path = imported.image_path.clone();
    }
    // Tags of the imported groups are replaced; other groups are kept.
    let in_imported_group =
        |entry: &String| parse_tag_entry(entry).0.is_some_and(|group| imported_groups.contains(group));
    let mut tags: Vec<String> = updated.types.iter().filter(|entry| !in_imported_group(entry)).cloned().collect();
    tags.extend(imported.types.iter().filter(|entry| in_imported_group(entry)).cloned());
    let mut before_sorted: Vec<&String> = updated.types.iter().filter(|entry| in_imported_group(entry)).collect();
    let mut after_sorted: Vec<&String> = imported.types.iter().filter(|entry| in_imported_group(entry)).collect();
    before_sorted.sort();
    after_sorted.sort();
    if before_sorted != after_sorted {
        let list = |entries: &[&String]| {
            entries.iter().map(|entry| parse_tag_entry(entry).1.to_string()).collect::<Vec<_>>().join(", ")
        };
        note("Tags", list(&before_sorted), list(&after_sorted));
        updated.types = tags;
    }
    for (key, value) in imported.extra_fields.iter() {
        let existing_key = updated.extra_fields.keys().find(|candidate| candidate.eq_ignore_ascii_case(key)).cloned();
        let store_key = existing_key.clone().unwrap_or_else(|| key.clone());
        let before = existing_key.as_ref().and_then(|found| updated.extra_fields.get(found)).cloned();
        if before.as_ref() != Some(value) {
            let text = |value: Option<&JsonValue>| {
                value.and_then(|value| crate::models::value_as_text(value)).unwrap_or_default()
            };
            note(&store_key, text(before.as_ref()), text(Some(value)));
            updated.extra_fields.insert(store_key, value.clone());
        }
    }
    updated.extra_fields.sort_keys();
    if imported.is_free_card != updated.is_free_card {
        note("Free card", updated.is_free_card.to_string(), imported.is_free_card.to_string());
        updated.is_free_card = imported.is_free_card;
    }
    if imported.is_scenario_card != updated.is_scenario_card {
        note("Scenario card", updated.is_scenario_card.to_string(), imported.is_scenario_card.to_string());
        updated.is_scenario_card = imported.is_scenario_card;
    }
    (updated, changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::build::build_import;
    use crate::import::mapping::{FieldMapping, ImportMapping, SourceValue, Target};
    use crate::import::scan::{extract_records, parse_source};

    fn mapping() -> ImportMapping {
        let field = |path: &str| SourceValue::Field(path.to_string());
        ImportMapping {
            mappings: vec![
                FieldMapping::new(field("code"), Target::Id),
                FieldMapping::new(field("name"), Target::Title),
                FieldMapping::new(field("pack"), Target::SetId),
                FieldMapping::new(field("type"), Target::Tag { group: "Type".into() }),
                FieldMapping::new(field("cost"), Target::Field { key: "cost".into() }),
                FieldMapping::new(field("img"), Target::ImageUrl),
            ],
            ..ImportMapping::default()
        }
    }

    fn import(text: &str) -> ImportOutput {
        build_import(&extract_records(&parse_source(text).unwrap(), ""), &mapping())
    }

    fn first_game() -> GameDefinition {
        let output = import(
            r#"[
            {"code": "1", "name": "Roland", "pack": "core", "type": "Investigator", "cost": 0},
            {"code": "2", "name": "Daisy", "pack": "core", "type": "Investigator", "cost": 2},
            {"code": "3", "name": "Old", "pack": "core", "type": "Asset", "cost": 1}
        ]"#,
        );
        let mut game = GameDefinition::new("g", "G");
        let plan = plan_import(&game, &output, MatchBy::Id, ExistingCards::Update);
        plan.apply(&mut game);
        game
    }

    #[test]
    fn importing_into_an_empty_game_adds_everything() {
        let game = first_game();
        assert_eq!(game.cards().len(), 3);
        assert_eq!(game.sets.len(), 1);
        assert_eq!(game.tag_groups[0].tags, ["Investigator", "Asset"]);
        assert!(game.field_schema.iter().any(|field| field.key == "cost"));
    }

    #[test]
    fn a_second_import_reports_new_changed_unchanged_and_missing_cards() {
        let game = first_game();
        let output = import(
            r#"[
            {"code": "1", "name": "Roland", "pack": "core", "type": "Investigator", "cost": 0},
            {"code": "2", "name": "Daisy Walker", "pack": "core", "type": "Investigator", "cost": 3, "img": "http://x/2.png"},
            {"code": "4", "name": "New", "pack": "core", "type": "Event", "cost": 1}
        ]"#,
        );
        let plan = plan_import(&game, &output, MatchBy::Id, ExistingCards::Update);
        assert_eq!(plan.summary(), "1 new, 1 changed, 1 unchanged, 1 not in the source");
        let change = &plan.changed_cards[0];
        assert_eq!(change.card_id, "2");
        let whats: Vec<&str> = change.changes.iter().map(|change| change.what.as_str()).collect();
        assert_eq!(whats, ["Title", "Image", "cost"]);
        assert_eq!(plan.missing_from_source, [("3".to_string(), "Old".to_string())]);
        assert_eq!(plan.new_tags, [("Type".to_string(), "Event".to_string())]);
        assert_eq!(plan.image_jobs.len(), 1);
        assert_eq!(plan.image_jobs[0].file_name, "2.png");
    }

    #[test]
    fn applying_a_plan_changes_only_what_it_lists_and_keeps_other_cards_shared() {
        let mut game = first_game();
        let snapshot = game.clone();
        let output =
            import(r#"[{"code": "2", "name": "Daisy Walker", "pack": "core", "type": "Investigator", "cost": 3}]"#);
        let plan = plan_import(&game, &output, MatchBy::Id, ExistingCards::Update);
        plan.apply(&mut game);
        assert_eq!(game.cards()[1].card_title, "Daisy Walker");
        assert_eq!(game.cards().len(), 3, "nothing is deleted");
        assert!(std::sync::Arc::ptr_eq(&snapshot.cards().shared()[0], &game.cards().shared()[0]));
        assert!(!std::sync::Arc::ptr_eq(&snapshot.cards().shared()[1], &game.cards().shared()[1]));
    }

    #[test]
    fn leaving_existing_cards_alone_only_adds_new_ones() {
        let game = first_game();
        let output = import(
            r#"[{"code": "1", "name": "Changed", "pack": "core"}, {"code": "9", "name": "Fresh", "pack": "core"}]"#,
        );
        let plan = plan_import(&game, &output, MatchBy::Id, ExistingCards::Leave);
        assert_eq!((plan.new_cards.len(), plan.changed_cards.len(), plan.unchanged_count), (1, 0, 1));
    }

    #[test]
    fn cards_can_be_matched_by_title_and_set_instead_of_id() {
        let game = first_game();
        let output =
            import(r#"[{"code": "other-id", "name": "roland", "pack": "core", "type": "Investigator", "cost": 5}]"#);
        let plan = plan_import(&game, &output, MatchBy::TitleAndSet, ExistingCards::Update);
        assert_eq!(plan.new_cards.len(), 0);
        assert_eq!(plan.changed_cards[0].card_id, "1");
    }
}
