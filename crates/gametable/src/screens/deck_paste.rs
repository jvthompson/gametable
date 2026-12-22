//! Deck lists as plain text: one card per line, "3 Card Title" (or "3x Card Title" or "Card Title x3"),
//! with an optional "# Deck name" line before each deck when the game builds several. The Deck Editor
//! copies its deck in this form and pastes it back; lines that name no card of the game are handed
//! to the "Fix unmatched cards" dialog, which offers the closest titles first.

use std::collections::{HashMap, VecDeque};

use gametable_core::models::{CardDefinition, GameDefinition};

use crate::app::Frame;
use crate::screens::deck_editor::DeckSlot;
use crate::screens::gamedef::list_picker_dialog::{ListPickerDialog, PickerEntry, PickerResponse};

/// The most suggestions offered for one unmatched line.
const MOST_SUGGESTIONS: usize = 5;

/// How alike a suggestion must be (0 to 1) to be offered at all.
const WEAKEST_SUGGESTION: f32 = 0.3;

/// One line of a pasted list.
#[derive(Debug, Clone, PartialEq)]
pub struct ListLine {
    /// The deck (by `deck_type`) a "# Deck name" line put this line in, if any.
    pub deck_type: Option<String>,
    pub count: i64,
    pub name: String,
}

/// Lower case with every run of other characters turned into one space, so "Ariel - On Human Legs"
/// and "ariel on human legs" compare equal.
pub fn normalize(text: &str) -> String {
    let mut normalized = String::new();
    for character in text.chars() {
        if character.is_alphanumeric() {
            normalized.extend(character.to_lowercase());
        } else if !normalized.ends_with(' ') && !normalized.is_empty() {
            normalized.push(' ');
        }
    }
    normalized.trim_end().to_string()
}

/// Reads a pasted list. Blank lines and lines starting with `//` are skipped, a line starting with
/// `#` (or ending with a colon) names a deck when it matches one of `slots`, and everything else is
/// a card line.
pub fn parse_deck_list(text: &str, slots: &[DeckSlot]) -> Vec<ListLine> {
    let mut lines = Vec::new();
    let mut current_deck: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let heading = line.strip_prefix('#').or_else(|| line.strip_suffix(':'));
        if let Some(heading) = heading {
            let wanted = normalize(heading);
            if let Some(slot) = slots.iter().find(|slot| normalize(&slot.label) == wanted) {
                current_deck = Some(slot.deck_type.clone());
            }
            continue;
        }
        let (count, name) = split_count_and_name(line);
        if !name.is_empty() {
            lines.push(ListLine { deck_type: current_deck.clone(), count, name });
        }
    }
    lines
}

/// "3 Title", "3x Title", "3 x Title" or "Title x3" give the count and the title; no count means 1.
fn split_count_and_name(line: &str) -> (i64, String) {
    let leading_digits: String = line.chars().take_while(char::is_ascii_digit).collect();
    if !leading_digits.is_empty() {
        let after_digits = &line[leading_digits.len()..];
        // "3 Card", "3x Card" and "3 x Card" count; "3rd Edition Card" and "3 Xenomorph" are titles.
        let title = if after_digits.starts_with(char::is_whitespace) {
            Some(strip_times_marker(after_digits.trim_start()))
        } else if starts_with_times_marker(after_digits) {
            Some(after_digits[1..].trim_start())
        } else {
            None
        };
        if let Some(title) = title
            && let Ok(count) = leading_digits.parse::<i64>()
        {
            return (count.max(1), title.trim().to_string());
        }
    }
    let lowered = line.to_lowercase();
    for marker in [" x", " ×"] {
        if let Some(position) = lowered.rfind(marker) {
            let digits = &line[position + marker.len()..];
            if !digits.is_empty()
                && digits.chars().all(|character| character.is_ascii_digit())
                && let Ok(count) = digits.parse::<i64>()
            {
                return (count.max(1), line[..position].trim().to_string());
            }
        }
    }
    (1, line.to_string())
}

/// True for an "x" (or "×") that stands alone before the title: "x Title".
fn starts_with_times_marker(text: &str) -> bool {
    let mut characters = text.chars();
    matches!(characters.next(), Some('x' | 'X' | '×')) && characters.next().is_some_and(char::is_whitespace)
}

/// `text` without a leading "x " multiplier.
fn strip_times_marker(text: &str) -> &str {
    if starts_with_times_marker(text) {
        text[text.chars().next().map_or(0, char::len_utf8)..].trim_start()
    } else {
        text
    }
}

/// The cards whose title equals `name` once both are normalised, in the game's order.
pub fn exact_matches<'a>(name: &str, game: &'a GameDefinition) -> Vec<&'a CardDefinition> {
    let wanted = normalize(name);
    if wanted.is_empty() {
        return Vec::new();
    }
    game.cards().iter().filter(|card| normalize(&card.card_title) == wanted).collect()
}

/// Edit distance between two strings, counting characters.
fn edit_distance(first: &str, second: &str) -> usize {
    let first: Vec<char> = first.chars().collect();
    let second: Vec<char> = second.chars().collect();
    let mut previous: Vec<usize> = (0..=second.len()).collect();
    for (row, first_character) in first.iter().enumerate() {
        let mut current = vec![row + 1];
        for (column, second_character) in second.iter().enumerate() {
            let substitution = previous[column] + usize::from(first_character != second_character);
            current.push(substitution.min(previous[column + 1] + 1).min(current[column] + 1));
        }
        previous = current;
    }
    previous[second.len()]
}

/// How alike two titles are, from 0 (nothing shared) to 1 (the same once normalised): the better of
/// the spelling similarity and the share of words they have in common, with a bonus when one
/// contains the other ("Ariel" inside "Ariel On Human Legs").
pub fn similarity(first: &str, second: &str) -> f32 {
    let (first, second) = (normalize(first), normalize(second));
    if first.is_empty() || second.is_empty() {
        return 0.0;
    }
    if first == second {
        return 1.0;
    }
    let longest = first.chars().count().max(second.chars().count()) as f32;
    let spelling = 1.0 - edit_distance(&first, &second) as f32 / longest;
    let first_words: Vec<&str> = first.split(' ').collect();
    let second_words: Vec<&str> = second.split(' ').collect();
    let shared = first_words.iter().filter(|word| second_words.contains(word)).count() as f32;
    let all_words = (first_words.len() + second_words.len()) as f32 - shared;
    let word_overlap = shared / all_words;
    let containment = if first.contains(&second) || second.contains(&first) { 0.6 } else { 0.0 };
    spelling.max(word_overlap).max(containment)
}

/// The cards whose titles look most like `name`, best first (a card per title, so printings with the
/// same title don't crowd the list).
pub fn suggestions<'a>(name: &str, game: &'a GameDefinition) -> Vec<&'a CardDefinition> {
    let mut scored: Vec<(f32, &CardDefinition)> = Vec::new();
    let mut seen_titles: HashMap<String, ()> = HashMap::new();
    for card in game.cards() {
        let title = normalize(&card.card_title);
        if seen_titles.insert(title, ()).is_some() {
            continue;
        }
        let score = similarity(name, &card.card_title);
        if score >= WEAKEST_SUGGESTION {
            scored.push((score, card));
        }
    }
    scored.sort_by(|first, second| second.0.total_cmp(&first.0));
    scored.into_iter().take(MOST_SUGGESTIONS).map(|(_, card)| card).collect()
}

/// The deck as text, ready to copy: `entries` are (deck label, [(title, copies)]) in deck order. A
/// "# Deck name" line is written before each deck only when the game builds more than one.
pub fn format_deck_list(decks: &[(String, Vec<(String, i64)>)]) -> String {
    let several = decks.len() > 1;
    let mut text = String::new();
    for (label, cards) in decks {
        if cards.is_empty() {
            continue;
        }
        if several {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!("# {label}\n"));
        }
        for (title, copies) in cards {
            text.push_str(&format!("{copies} {title}\n"));
        }
    }
    text
}

/// A card found for a pasted line, and the deck it goes to.
#[derive(Debug, Clone, PartialEq)]
pub struct PastedCard {
    pub deck_type: String,
    pub card_id: String,
    pub count: i64,
}

/// A pasted line no card matched exactly, waiting for the player to pick the card (or skip it).
#[derive(Debug, Clone, PartialEq)]
struct UnmatchedLine {
    deck_type: String,
    count: i64,
    name: String,
}

/// What a finished review hands back.
#[derive(Debug, Clone, PartialEq)]
pub struct PasteOutcome {
    pub cards: Vec<PastedCard>,
    /// Lines the player chose not to resolve.
    pub skipped_lines: usize,
}

/// The "Fix unmatched cards" step after a paste: lines that matched are kept, and each line that
/// did not asks which card was meant, with the closest titles first and a filter over the whole
/// card library for titles that look nothing alike.
pub struct PasteReview {
    resolved: Vec<PastedCard>,
    pending: VecDeque<UnmatchedLine>,
    picker: Option<ListPickerDialog>,
    skipped_lines: usize,
}

/// The picker entry that stops asking about the rest.
const SKIP_ALL_KEY: &str = "\u{0}skip-all";

impl PasteReview {
    /// Matches every line against the game. A title several cards share goes to the first of them the
    /// collection can supply (any, outside collection mode).
    pub fn new(
        lines: Vec<ListLine>,
        game: &GameDefinition,
        active_deck_type: &str,
        owned: Option<&HashMap<String, i64>>,
    ) -> PasteReview {
        let mut resolved = Vec::new();
        let mut pending = VecDeque::new();
        for line in lines {
            let deck_type = line.deck_type.unwrap_or_else(|| active_deck_type.to_string());
            let matches = exact_matches(&line.name, game);
            let in_collection = |card: &CardDefinition| {
                owned.is_none_or(|owned| {
                    card.unownable || card.is_free_card || owned.get(&card.id).copied().unwrap_or(0) > 0
                })
            };
            let chosen = matches.iter().copied().find(|card| in_collection(card)).or(matches.first().copied());
            match chosen {
                Some(card) => resolved.push(PastedCard { deck_type, card_id: card.id.clone(), count: line.count }),
                None => pending.push_back(UnmatchedLine { deck_type, count: line.count, name: line.name }),
            }
        }
        PasteReview { resolved, pending, picker: None, skipped_lines: 0 }
    }

    /// How many lines still need an answer.
    pub fn unmatched_count(&self) -> usize {
        self.pending.len()
    }

    /// The picker for a waiting line: a skip-all entry when more lines wait, then the closest titles,
    /// then every other card by title.
    fn picker_for(line: &UnmatchedLine, remaining: usize, game: &GameDefinition) -> ListPickerDialog {
        let mut entries = Vec::new();
        if remaining > 1 {
            let label = format!("Skip the other {} unmatched lines", remaining - 1);
            entries.push(PickerEntry::new(SKIP_ALL_KEY, label));
        }
        let similar = suggestions(&line.name, game);
        let similar_ids: Vec<&str> = similar.iter().map(|card| card.id.as_str()).collect();
        let set_of = |card: &CardDefinition| card.set_id.clone().unwrap_or_else(|| "No set".to_string());
        for card in &similar {
            let detail = format!("Similar title  ·  {}", set_of(card));
            entries.push(PickerEntry::new(card.id.clone(), card.card_title.clone()).detail(detail));
        }
        let mut others: Vec<&CardDefinition> =
            game.cards().iter().filter(|card| !similar_ids.contains(&card.id.as_str())).collect();
        others.sort_by_key(|card| normalize(&card.card_title));
        for card in others {
            entries.push(PickerEntry::new(card.id.clone(), card.card_title.clone()).detail(set_of(card)));
        }
        let title = format!("Which card is \"{}\"? ({}x, {} left)", line.name, line.count, remaining);
        ListPickerDialog::new("de:pastefix", title, "This game has no cards.", entries)
    }

    /// One frame: asks about the first unmatched line, and returns the outcome once none are left.
    pub fn show(&mut self, frame: &mut Frame, game: &GameDefinition) -> Option<PasteOutcome> {
        let Some(line) = self.pending.front().cloned() else {
            return Some(PasteOutcome { cards: std::mem::take(&mut self.resolved), skipped_lines: self.skipped_lines });
        };
        let remaining = self.pending.len();
        let picker = self.picker.get_or_insert_with(|| PasteReview::picker_for(&line, remaining, game));
        match picker.show(frame) {
            PickerResponse::Open => {}
            PickerResponse::Picked(key) if key == SKIP_ALL_KEY => {
                self.skipped_lines += self.pending.len();
                self.pending.clear();
                self.picker = None;
            }
            PickerResponse::Picked(card_id) => {
                self.pending.pop_front();
                self.resolved.push(PastedCard { deck_type: line.deck_type, card_id, count: line.count });
                self.picker = None;
            }
            PickerResponse::Cancelled => {
                self.pending.pop_front();
                self.skipped_lines += 1;
                self.picker = None;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> Vec<DeckSlot> {
        vec![
            DeckSlot { deck_type: "main_deck".into(), label: "Draw Pile".into(), required: true },
            DeckSlot { deck_type: "side".into(), label: "Side Deck".into(), required: false },
        ]
    }

    #[test]
    fn counts_are_read_in_the_common_spellings() {
        assert_eq!(split_count_and_name("3 Lightning Bolt"), (3, "Lightning Bolt".to_string()));
        assert_eq!(split_count_and_name("3x Lightning Bolt"), (3, "Lightning Bolt".to_string()));
        assert_eq!(split_count_and_name("3 x Lightning Bolt"), (3, "Lightning Bolt".to_string()));
        assert_eq!(split_count_and_name("Lightning Bolt x3"), (3, "Lightning Bolt".to_string()));
        assert_eq!(split_count_and_name("Lightning Bolt"), (1, "Lightning Bolt".to_string()));
        assert_eq!(split_count_and_name("3rd Edition Dragon"), (1, "3rd Edition Dragon".to_string()));
        assert_eq!(split_count_and_name("2 Xenomorph"), (2, "Xenomorph".to_string()));
        assert_eq!(split_count_and_name("3xFoo"), (1, "3xFoo".to_string()));
    }

    #[test]
    fn deck_headings_switch_decks_and_unknown_headings_are_ignored() {
        let text = "// my list\n# Draw Pile\n2 Alpha\n\nSide Deck:\n1 Beta\n# Nonsense\n1 Gamma\n";
        let lines = parse_deck_list(text, &slots());
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].deck_type.as_deref(), Some("main_deck"));
        assert_eq!(lines[1].deck_type.as_deref(), Some("side"));
        assert_eq!(lines[2].deck_type.as_deref(), Some("side"), "an unknown heading changes nothing");
    }

    #[test]
    fn titles_compare_without_case_or_punctuation() {
        assert_eq!(normalize("Ariel - On Human Legs"), "ariel on human legs");
        assert_eq!(normalize("  ARIEL, on human legs! "), "ariel on human legs");
    }

    #[test]
    fn close_spellings_and_shared_words_score_high() {
        assert!(similarity("Lightning Bolt", "lightning bolt") > 0.99);
        assert!(similarity("Lightening Bolt", "Lightning Bolt") > 0.85);
        assert!(similarity("Ariel", "Ariel On Human Legs") >= 0.6);
        assert!(similarity("Dragon", "Completely Different") < WEAKEST_SUGGESTION);
        assert_eq!(similarity("", "Anything"), 0.0);
    }

    #[test]
    fn the_copied_list_pastes_back_the_same() {
        let decks = vec![
            ("Draw Pile".to_string(), vec![("Alpha".to_string(), 2), ("Beta".to_string(), 1)]),
            ("Side Deck".to_string(), vec![("Gamma".to_string(), 3)]),
        ];
        let text = format_deck_list(&decks);
        assert_eq!(text, "# Draw Pile\n2 Alpha\n1 Beta\n\n# Side Deck\n3 Gamma\n");
        let lines = parse_deck_list(&text, &slots());
        assert_eq!(
            lines,
            vec![
                ListLine { deck_type: Some("main_deck".into()), count: 2, name: "Alpha".into() },
                ListLine { deck_type: Some("main_deck".into()), count: 1, name: "Beta".into() },
                ListLine { deck_type: Some("side".into()), count: 3, name: "Gamma".into() },
            ]
        );
    }

    #[test]
    fn a_single_deck_is_copied_without_headings() {
        let decks = vec![("Deck".to_string(), vec![("Alpha".to_string(), 2)])];
        assert_eq!(format_deck_list(&decks), "2 Alpha\n");
    }
}
