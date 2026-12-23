//! What the selected cards have in common, for the bulk form: which of its fields hold different values on
//! different cards ("mixed"), and for each tag whether all, some or none of the cards have it.

use std::collections::HashMap;

use gametable_core::models::CardDefinition;
use gametable_core::tag_match::parse_tag_entry;

/// How many of the selected cards have a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagPresence {
    All,
    Some,
    None,
}

/// Which of the bulk form's fields differ between the selected cards.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MixedFields {
    pub orientation: bool,
    pub set: bool,
    pub card_back: bool,
    pub back_orientation: bool,
    pub unownable: bool,
    pub free_card: bool,
    pub scenario_card: bool,
}

/// The selected cards, summed up once so that drawing the form every frame costs nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BulkSummary {
    pub card_count: usize,
    pub mixed: MixedFields,
    /// How many cards have each tag entry, by (group name or `None` for a bare legacy entry, tag).
    tag_counts: HashMap<(Option<String>, String), usize>,
}

impl BulkSummary {
    pub fn of<'a>(cards: impl IntoIterator<Item = &'a CardDefinition>) -> BulkSummary {
        let mut summary = BulkSummary::default();
        let mut first: Option<&CardDefinition> = None;
        for card in cards {
            summary.card_count += 1;
            match first {
                None => first = Some(card),
                Some(first) => {
                    let mixed = &mut summary.mixed;
                    mixed.orientation |= card.orientation != first.orientation;
                    mixed.set |= card.set_id != first.set_id;
                    mixed.card_back |= card.card_back_id != first.card_back_id;
                    mixed.back_orientation |= card.unique_back_orientation != first.unique_back_orientation;
                    mixed.unownable |= card.unownable != first.unownable;
                    mixed.free_card |= card.is_free_card != first.is_free_card;
                    mixed.scenario_card |= card.is_scenario_card != first.is_scenario_card;
                }
            }
            // A card that lists a tag twice still has it once.
            let mut entries: Vec<&String> = card.types.iter().collect();
            entries.sort();
            entries.dedup();
            for entry in entries {
                let (group, tag) = parse_tag_entry(entry);
                *summary.tag_counts.entry((group.map(str::to_string), tag.to_string())).or_default() += 1;
            }
        }
        summary
    }

    /// Whether all, some or none of the cards have the tag (a bare legacy entry counts for any group).
    pub fn tag_presence(&self, group: &str, tag: &str) -> TagPresence {
        let count_of = |group: Option<&str>| {
            self.tag_counts.get(&(group.map(str::to_string), tag.to_string())).copied().unwrap_or(0)
        };
        let count = (count_of(Some(group)) + count_of(None)).min(self.card_count);
        match count {
            0 => TagPresence::None,
            count if count >= self.card_count => TagPresence::All,
            _ => TagPresence::Some,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::CardOrientation;

    fn card(id: &str, types: &[&str]) -> CardDefinition {
        CardDefinition { types: types.iter().map(|tag| tag.to_string()).collect(), ..CardDefinition::new(id, id) }
    }

    #[test]
    fn identical_cards_have_nothing_mixed() {
        let cards = [card("a", &["Type|Hero"]), card("b", &["Type|Hero"])];
        let summary = BulkSummary::of(&cards);
        assert_eq!(summary.mixed, MixedFields::default());
        assert_eq!(summary.card_count, 2);
        assert_eq!(summary.tag_presence("Type", "Hero"), TagPresence::All);
        assert_eq!(summary.tag_presence("Type", "Villain"), TagPresence::None);
    }

    #[test]
    fn fields_that_differ_are_marked_mixed_and_only_those() {
        let mut second = card("b", &[]);
        second.orientation = CardOrientation::Left;
        second.unownable = true;
        second.set_id = Some("s".into());
        let cards = [card("a", &[]), second, card("c", &[])];
        let mixed = BulkSummary::of(&cards).mixed;
        assert!(mixed.orientation && mixed.unownable && mixed.set);
        assert!(!mixed.card_back && !mixed.back_orientation && !mixed.free_card && !mixed.scenario_card);
    }

    #[test]
    fn a_tag_some_of_the_cards_have_is_partial_and_legacy_entries_count_for_any_group() {
        let cards =
            [card("a", &["Type|Hero", "Rare"]), card("b", &["Type|Hero", "Type|Hero"]), card("c", &["Faction|Hero"])];
        let summary = BulkSummary::of(&cards);
        assert_eq!(
            summary.tag_presence("Type", "Hero"),
            TagPresence::Some,
            "two of three (a twice-listed tag counts once)"
        );
        assert_eq!(summary.tag_presence("Faction", "Hero"), TagPresence::Some);
        assert_eq!(summary.tag_presence("Rarity", "Rare"), TagPresence::Some, "a bare Rare on one card");
        let all = [card("a", &["Rare"]), card("b", &["Rarity|Rare"])];
        assert_eq!(BulkSummary::of(&all).tag_presence("Rarity", "Rare"), TagPresence::All);
        assert_eq!(BulkSummary::of(&[] as &[CardDefinition]).tag_presence("x", "y"), TagPresence::None);
    }
}
