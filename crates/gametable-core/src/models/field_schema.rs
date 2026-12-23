//! The card fields a game declares: which extra-data keys exist, what kind of value each holds, and
//! how they are used (filtering, sorting). A card's values stay in its `extraFields`; the schema says how
//! to read, check, sort and filter them.
//!
//! A game without a schema works as before (every key is free text). [`infer_field_schema`] proposes one
//! from the cards a game already has.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::json_fields::{FieldReader, SparseObjectWriter, string_list_to_json};
use super::{CardDefinition, CardList, FieldKind, ModelError};
use crate::json::JsonValue;

/// One declared card field.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDefinition {
    /// The key in each card's `extraFields`.
    pub key: String,
    /// What the editor shows for it.
    pub label: String,
    pub kind: FieldKind,
    /// The allowed values of a `Choice` field.
    pub choices: Vec<String>,
    /// Offered as a filter in the card filter bars.
    pub filterable: bool,
    /// Offered as a sort order in the card filter bars.
    pub sortable: bool,
}

impl FieldDefinition {
    pub fn new(key: impl Into<String>, kind: FieldKind) -> FieldDefinition {
        let key = key.into();
        FieldDefinition {
            label: label_from_key(&key),
            key,
            kind,
            choices: Vec::new(),
            filterable: false,
            sortable: false,
        }
    }

    pub fn from_json(value: &JsonValue) -> Result<Self, ModelError> {
        let fields = FieldReader::new(value, "FieldDefinition")?;
        let key = fields.required_string("key")?;
        Ok(Self {
            label: fields.optional_string("label")?.unwrap_or_else(|| label_from_key(&key)),
            key,
            kind: fields.enum_or_default("kind", FieldKind::Text, "FieldDefinition.kind")?,
            choices: fields.string_list("choices")?,
            filterable: fields.flag_is_exactly_true("filterable"),
            sortable: fields.flag_is_exactly_true("sortable"),
        })
    }

    pub fn to_json(&self) -> JsonValue {
        let choices = (!self.choices.is_empty()).then(|| string_list_to_json(&self.choices));
        SparseObjectWriter::new()
            .field("key", &self.key)
            .field("label", &self.label)
            .unless_default("kind", self.kind.as_json_str(), "text")
            .optional("choices", choices)
            .flag_when_true("filterable", self.filterable)
            .flag_when_true("sortable", self.sortable)
            .finish_value()
    }

    /// Reads one text value as this field's kind. `Ok(None)` for a blank value (nothing set).
    pub fn parse(&self, text: &str) -> Result<Option<FieldValue>, FieldValueProblem> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let problem = |message: &str| FieldValueProblem { message: message.to_string() };
        match self.kind {
            FieldKind::Text | FieldKind::LongText => Ok(Some(FieldValue::Text(text.to_string()))),
            FieldKind::Integer => trimmed
                .parse::<i64>()
                .map(|number| Some(FieldValue::Integer(number)))
                .map_err(|_| problem("not a whole number")),
            FieldKind::Decimal => match trimmed.parse::<f64>() {
                Ok(number) if number.is_finite() => Ok(Some(FieldValue::Decimal(number))),
                _ => Err(problem("not a number")),
            },
            FieldKind::Flag => match trimmed.to_ascii_lowercase().as_str() {
                "true" | "yes" => Ok(Some(FieldValue::Flag(true))),
                "false" | "no" => Ok(Some(FieldValue::Flag(false))),
                _ => Err(problem("not yes or no")),
            },
            FieldKind::Choice => self
                .choices
                .iter()
                .find(|choice| choice.eq_ignore_ascii_case(trimmed))
                .map(|choice| Some(FieldValue::Text(choice.clone())))
                .ok_or_else(|| problem("not one of the choices")),
        }
    }

    /// A card's value for this field: `None` when the card has none (or a blank one).
    pub fn value_of(&self, card: &CardDefinition) -> Option<Result<FieldValue, FieldValueProblem>> {
        let text = card.extra_fields.get(&self.key).and_then(value_as_text)?;
        self.parse(&text).transpose()
    }

    /// Whether the field's values are numbers (sorted and filtered by size).
    pub fn is_numeric(&self) -> bool {
        matches!(self.kind, FieldKind::Integer | FieldKind::Decimal)
    }
}

/// A value read as its field's kind.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Text(String),
    Integer(i64),
    Decimal(f64),
    Flag(bool),
}

impl FieldValue {
    pub fn as_number(&self) -> Option<f64> {
        match self {
            FieldValue::Integer(number) => Some(*number as f64),
            FieldValue::Decimal(number) => Some(*number),
            _ => None,
        }
    }
}

/// Orders two values of one field: numbers by size, text ignoring case, `no` before `yes`; a card
/// with no value comes after every card that has one.
pub fn compare_field_values(first: Option<&FieldValue>, second: Option<&FieldValue>) -> Ordering {
    match (first, second) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(first), Some(second)) => match (first.as_number(), second.as_number()) {
            (Some(first), Some(second)) => first.total_cmp(&second),
            _ => match (first, second) {
                (FieldValue::Flag(first), FieldValue::Flag(second)) => first.cmp(second),
                (FieldValue::Text(first), FieldValue::Text(second)) => first.to_lowercase().cmp(&second.to_lowercase()),
                // Mixed kinds only meet when a value didn't parse: keep them stable.
                _ => Ordering::Equal,
            },
        },
    }
}

/// Why a value doesn't fit its field.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldValueProblem {
    pub message: String,
}

/// An extra-data value as text: strings as they are, numbers and flags written out.
pub fn value_as_text(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => Some(text.clone()),
        JsonValue::Number(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
            Some(format!("{}", *number as i64))
        }
        JsonValue::Number(number) => Some(number.to_string()),
        JsonValue::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// "encounterSet", "encounter_set" and "Card Number" as "Encounter Set", "Encounter Set" and
/// "Card Number".
pub fn label_from_key(key: &str) -> String {
    let mut label = String::new();
    let mut previous_was_lowercase = false;
    for character in key.chars() {
        if character == '_' || character == '-' {
            label.push(' ');
            previous_was_lowercase = false;
            continue;
        }
        if character.is_uppercase() && previous_was_lowercase {
            label.push(' ');
        }
        previous_was_lowercase = character.is_lowercase();
        label.push(character);
    }
    let mut capitalised = String::with_capacity(label.len());
    let mut at_word_start = true;
    for character in label.chars() {
        if at_word_start && character.is_alphabetic() {
            capitalised.extend(character.to_uppercase());
        } else {
            capitalised.push(character);
        }
        at_word_start = character == ' ';
    }
    capitalised
}

/// A schema proposed from a game's cards.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FieldInference {
    pub fields: Vec<FieldDefinition>,
    /// Keys that differ only by case ("Text" and "text") and would be merged into one field.
    pub key_merges: Vec<KeyMerge>,
}

/// Spellings of one key that differ only by case. The most used spelling wins.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyMerge {
    pub canonical: String,
    /// The other spellings.
    pub variants: Vec<String>,
}

/// What was seen under one (case-folded) key.
#[derive(Default)]
struct KeyStatistics {
    spellings: Vec<(String, usize)>,
    values: Vec<String>,
}

/// Proposes a schema from the cards' extra data: a whole-number field when every value is one, a number
/// when every value is, yes/no when they all are, a choice field when there are few distinct values among
/// many cards, long text for values that run long or have line breaks, otherwise text. Keys that differ
/// only by case are reported in `key_merges` and treated as one field; nothing is changed in the cards.
pub fn infer_field_schema(cards: &CardList) -> FieldInference {
    let mut order: Vec<String> = Vec::new();
    let mut by_folded_key: HashMap<String, KeyStatistics> = HashMap::new();
    for card in cards.iter() {
        for (key, value) in card.extra_fields.iter() {
            let folded = key.to_lowercase();
            let statistics = by_folded_key.entry(folded.clone()).or_insert_with(|| {
                order.push(folded.clone());
                KeyStatistics::default()
            });
            match statistics.spellings.iter_mut().find(|(spelling, _)| spelling == key) {
                Some((_, count)) => *count += 1,
                None => statistics.spellings.push((key.clone(), 1)),
            }
            if let Some(text) = value_as_text(value) {
                statistics.values.push(text);
            }
        }
    }

    let mut inference = FieldInference::default();
    for folded in order {
        let statistics = &by_folded_key[&folded];
        let canonical =
            statistics.spellings.iter().max_by_key(|(_, count)| *count).map(|(spelling, _)| spelling.clone());
        // `max_by_key` keeps the last maximum; prefer the first spelling seen among equals.
        let most_used = statistics.spellings.iter().map(|(_, count)| *count).max().unwrap_or(0);
        let canonical = statistics
            .spellings
            .iter()
            .find(|(_, count)| *count == most_used)
            .map(|(spelling, _)| spelling.clone())
            .or(canonical)
            .unwrap_or_default();
        if statistics.spellings.len() > 1 {
            let variants = statistics
                .spellings
                .iter()
                .map(|(spelling, _)| spelling.clone())
                .filter(|spelling| *spelling != canonical)
                .collect();
            inference.key_merges.push(KeyMerge { canonical: canonical.clone(), variants });
        }
        let mut field = FieldDefinition::new(canonical, infer_kind(&statistics.values));
        if field.kind == FieldKind::Choice {
            let mut distinct: Vec<String> = Vec::new();
            for value in &statistics.values {
                let trimmed = value.trim();
                if !trimmed.is_empty() && !distinct.iter().any(|known| known.eq_ignore_ascii_case(trimmed)) {
                    distinct.push(trimmed.to_string());
                }
            }
            distinct.sort_by_key(|value| value.to_lowercase());
            field.choices = distinct;
        }
        // Numbers and choices are what people filter and sort by.
        field.sortable = field.is_numeric() || field.kind == FieldKind::Choice;
        field.filterable = field.sortable;
        inference.fields.push(field);
    }
    inference
}

/// The largest number of distinct values a field can have and still be a choice.
const MOST_CHOICES: usize = 12;
/// A choice field needs at least this many values to be called a choice (a field set on three cards
/// is just text).
const FEWEST_VALUES_FOR_A_CHOICE: usize = 20;
/// A value longer than this makes a field long text.
const LONGEST_SHORT_TEXT: usize = 80;

fn infer_kind(values: &[String]) -> FieldKind {
    let filled: Vec<&str> = values.iter().map(|value| value.trim()).filter(|value| !value.is_empty()).collect();
    if filled.is_empty() {
        return FieldKind::Text;
    }
    if filled.iter().all(|value| value.parse::<i64>().is_ok()) {
        return FieldKind::Integer;
    }
    if filled.iter().all(|value| value.parse::<f64>().is_ok_and(f64::is_finite)) {
        return FieldKind::Decimal;
    }
    let is_flag = |value: &&str| matches!(value.to_ascii_lowercase().as_str(), "true" | "false" | "yes" | "no");
    if filled.iter().all(is_flag) {
        return FieldKind::Flag;
    }
    if filled.iter().any(|value| value.len() > LONGEST_SHORT_TEXT || value.contains('\n')) {
        return FieldKind::LongText;
    }
    let mut distinct: Vec<String> = Vec::new();
    for value in &filled {
        let lowered = value.to_lowercase();
        if !distinct.contains(&lowered) {
            distinct.push(lowered);
            if distinct.len() > MOST_CHOICES {
                break;
            }
        }
    }
    // One repeated value is not a list of choices.
    let is_a_list = (2..=MOST_CHOICES).contains(&distinct.len());
    if is_a_list && filled.len() >= FEWEST_VALUES_FOR_A_CHOICE && distinct.len() * 4 <= filled.len() {
        return FieldKind::Choice;
    }
    FieldKind::Text
}

/// Rewrites every card's `extraFields` so each merged key uses its canonical spelling. A card that has
/// both spellings keeps the canonical one's value. Returns how many cards changed.
pub fn apply_key_merges(cards: &mut CardList, merges: &[KeyMerge]) -> usize {
    let mut changed = 0;
    for merge in merges {
        let has_variant =
            |card: &CardDefinition| merge.variants.iter().any(|variant| card.extra_fields.contains_key(variant));
        cards.edit_where(has_variant, |card| {
            let mut moved = None;
            for variant in &merge.variants {
                if let Some(value) = card.extra_fields.remove(variant) {
                    moved.get_or_insert(value);
                }
            }
            if let Some(value) = moved
                && !card.extra_fields.contains_key(&merge.canonical)
            {
                card.extra_fields.insert(merge.canonical.clone(), value);
            }
            card.extra_fields.sort_keys();
            changed += 1;
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, extras: &[(&str, &str)]) -> CardDefinition {
        let mut card = CardDefinition::new(id, id);
        for (key, value) in extras {
            card.extra_fields.insert(*key, JsonValue::String(value.to_string()));
        }
        card.extra_fields.sort_keys();
        card
    }

    fn field(kind: FieldKind) -> FieldDefinition {
        FieldDefinition::new("f", kind)
    }

    #[test]
    fn values_are_read_as_their_fields_kind() {
        assert_eq!(field(FieldKind::Integer).parse(" 12 "), Ok(Some(FieldValue::Integer(12))));
        assert_eq!(field(FieldKind::Integer).parse("-3"), Ok(Some(FieldValue::Integer(-3))));
        assert!(field(FieldKind::Integer).parse("12/15").is_err());
        assert!(field(FieldKind::Integer).parse("1.5").is_err());
        assert_eq!(field(FieldKind::Decimal).parse("1.5"), Ok(Some(FieldValue::Decimal(1.5))));
        assert_eq!(field(FieldKind::Flag).parse("Yes"), Ok(Some(FieldValue::Flag(true))));
        assert!(field(FieldKind::Flag).parse("maybe").is_err());
        assert_eq!(field(FieldKind::Text).parse(""), Ok(None), "blank is nothing set");
        assert_eq!(field(FieldKind::Integer).parse("   "), Ok(None));
        let mut choice = field(FieldKind::Choice);
        choice.choices = vec!["Common".into(), "Rare".into()];
        assert_eq!(choice.parse("rare"), Ok(Some(FieldValue::Text("Rare".into()))), "the spelling in the list wins");
        assert!(choice.parse("Epic").is_err());
    }

    #[test]
    fn numbers_sort_by_size_and_missing_values_last() {
        let ten = FieldValue::Integer(10);
        let two = FieldValue::Integer(2);
        assert_eq!(compare_field_values(Some(&two), Some(&ten)), Ordering::Less, "2 before 10, unlike as text");
        assert_eq!(compare_field_values(None, Some(&two)), Ordering::Greater);
        assert_eq!(compare_field_values(Some(&two), None), Ordering::Less);
        assert_eq!(compare_field_values(None, None), Ordering::Equal);
        let (b, a) = (FieldValue::Text("b".into()), FieldValue::Text("A".into()));
        assert_eq!(compare_field_values(Some(&a), Some(&b)), Ordering::Less, "text ignores case");
    }

    #[test]
    fn a_cards_value_comes_from_its_extra_fields_as_text_or_number() {
        let mut cost = field(FieldKind::Integer);
        cost.key = "cost".to_string();
        let mut with_text = card("a", &[("cost", "3")]);
        assert_eq!(cost.value_of(&with_text), Some(Ok(FieldValue::Integer(3))));
        with_text.extra_fields.insert("cost", JsonValue::Number(4.0));
        assert_eq!(cost.value_of(&with_text), Some(Ok(FieldValue::Integer(4))), "a JSON number reads the same");
        assert_eq!(cost.value_of(&card("b", &[])), None);
        assert!(cost.value_of(&card("c", &[("cost", "lots")])).unwrap().is_err());
    }

    #[test]
    fn the_schema_round_trips_through_json_and_omits_defaults() {
        let mut cost = FieldDefinition::new("cost", FieldKind::Integer);
        cost.filterable = true;
        let plain = FieldDefinition::new("flavor", FieldKind::Text);
        let json = cost.to_json();
        assert_eq!(FieldDefinition::from_json(&json).unwrap(), cost);
        let plain_json = plain.to_json();
        assert!(plain_json.get("kind").is_none() && plain_json.get("filterable").is_none());
        assert_eq!(FieldDefinition::from_json(&plain_json).unwrap(), plain);
        assert_eq!(FieldDefinition::new("encounterSet", FieldKind::Text).label, "Encounter Set");
    }

    #[test]
    fn a_game_writes_its_schema_only_when_it_has_one() {
        use super::super::GameDefinition;
        let mut game = GameDefinition::new("g", "Game");
        assert!(
            game.to_json().get("fieldSchema").is_none(),
            "a game without a schema writes none, so its file is unchanged"
        );
        let mut cost = FieldDefinition::new("cost", FieldKind::Integer);
        cost.sortable = true;
        game.field_schema.push(cost);
        let json = game.to_json();
        assert!(json.get("fieldSchema").is_some());
        assert_eq!(GameDefinition::from_json(&json).unwrap().field_schema, game.field_schema);
    }

    #[test]
    fn cards_sort_by_a_declared_field_numerically_with_missing_values_last() {
        use crate::card_filters::{CardSortOrder, sort_card_definitions_with_fields};
        let cards = [
            card("ten", &[("cost", "10")]),
            card("none", &[]),
            card("two", &[("cost", "2")]),
            card("nine", &[("cost", "9")]),
        ];
        let references: Vec<&CardDefinition> = cards.iter().collect();
        let order = CardSortOrder::from_key(&CardSortOrder::field_key("cost"));
        assert_eq!(order, CardSortOrder::ByField("field:cost".to_string()));
        let ids = |sorted: Vec<&CardDefinition>| sorted.iter().map(|card| card.id.clone()).collect::<Vec<_>>();

        let schema = [FieldDefinition::new("cost", FieldKind::Integer)];
        let by_size = sort_card_definitions_with_fields(&references, &order, &[], &[], &schema);
        assert_eq!(ids(by_size), ["two", "nine", "ten", "none"]);

        // Without the schema the same key sorts as text: "10" before "2".
        let as_text = sort_card_definitions_with_fields(&references, &order, &[], &[], &[]);
        assert_eq!(ids(as_text), ["ten", "two", "nine", "none"]);
    }

    #[test]
    fn labels_are_made_readable() {
        assert_eq!(label_from_key("encounterSet"), "Encounter Set");
        assert_eq!(label_from_key("encounter_set"), "Encounter Set");
        assert_eq!(label_from_key("Card Number"), "Card Number");
        assert_eq!(label_from_key("xp"), "Xp");
    }

    #[test]
    fn kinds_are_inferred_from_the_values() {
        let mut cards: Vec<CardDefinition> = Vec::new();
        for index in 0..30 {
            cards.push(card(
                &format!("c{index}"),
                &[
                    ("cost", &(index % 6).to_string()),
                    ("ratio", &format!("{}.5", index % 4)),
                    ("rarity", ["Common", "Rare", "Epic"][index % 3]),
                    ("unique", if index % 2 == 0 { "yes" } else { "no" }),
                    ("points", "12/15"),
                    ("flavor", &format!("A longer sentence that nobody else shares number {index}, running on and on and on until it passes eighty characters.")),
                    ("illustrator", &format!("Artist {index}")),
                ],
            ));
        }
        let inference = infer_field_schema(&CardList::from(cards));
        let kind_of = |key: &str| inference.fields.iter().find(|field| field.key == key).map(|field| field.kind);
        assert_eq!(kind_of("cost"), Some(FieldKind::Integer));
        assert_eq!(kind_of("ratio"), Some(FieldKind::Decimal));
        assert_eq!(kind_of("rarity"), Some(FieldKind::Choice));
        assert_eq!(kind_of("unique"), Some(FieldKind::Flag));
        assert_eq!(kind_of("points"), Some(FieldKind::Text), "a pair like 12/15 stays text");
        assert_eq!(kind_of("flavor"), Some(FieldKind::LongText));
        assert_eq!(kind_of("illustrator"), Some(FieldKind::Text), "30 different values are not a choice");
        let rarity = inference.fields.iter().find(|field| field.key == "rarity").unwrap();
        assert_eq!(rarity.choices, ["Common", "Epic", "Rare"]);
        assert!(inference.fields.iter().find(|field| field.key == "cost").unwrap().sortable);
        assert!(inference.key_merges.is_empty());
    }

    #[test]
    fn keys_that_differ_only_by_case_are_reported_and_merged() {
        let cards = CardList::from(vec![
            card("a", &[("Text", "one")]),
            card("b", &[("text", "two")]),
            card("c", &[("text", "three")]),
            card("d", &[("text", "four"), ("Text", "ignored")]),
        ]);
        let inference = infer_field_schema(&cards);
        assert_eq!(inference.fields.len(), 1, "one field for both spellings");
        assert_eq!(inference.fields[0].key, "text", "the most used spelling wins");
        assert_eq!(inference.key_merges, vec![KeyMerge { canonical: "text".into(), variants: vec!["Text".into()] }]);

        let mut merged = cards.clone();
        let changed = apply_key_merges(&mut merged, &inference.key_merges);
        assert_eq!(changed, 2, "cards a and d had the other spelling");
        assert_eq!(merged[0].extra_fields.get("text").and_then(JsonValue::as_str), Some("one"));
        assert!(merged[0].extra_fields.get("Text").is_none());
        assert_eq!(
            merged[3].extra_fields.get("text").and_then(JsonValue::as_str),
            Some("four"),
            "the canonical value is kept"
        );
        assert!(merged[3].extra_fields.get("Text").is_none());
        // Untouched cards are still shared with the original list.
        assert!(std::sync::Arc::ptr_eq(&cards.shared()[1], &merged.shared()[1]));
    }
}
