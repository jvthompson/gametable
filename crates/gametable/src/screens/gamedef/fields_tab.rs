//! The Fields page: the card fields a game declares (what each extra-data key is called, what kind of
//! value it holds, and whether the card lists can filter or sort by it). The values themselves stay on
//! the cards; this page says how to read, check, sort and filter them.

use gametable_core::models::{
    CardDefinition, FieldDefinition, FieldKind, KeyMerge, apply_key_merges, infer_field_schema,
};

use crate::app::Frame;
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::common::{FIELD_HEIGHT, GAP, PAD, StableKeys, TypedText};
use crate::ui::components::move_item;
use crate::ui::context::Rect;
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::master_detail::{DETAIL_HEADER_HEIGHT, FormLayout, ListRow, MasterList, RowAction, RowLeading};
use crate::ui::overlays::ConfirmResponse;
use crate::ui::panel::clamp_selection;
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{Weight, fixed};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice, ScrollbarStyle, ToggleOptions};

const LIST_WIDTH: f32 = 300.0;
/// How many cards whose value doesn't fit the field are named on the page.
const EXAMPLES_SHOWN: usize = 3;

/// How a field kind is described to the designer.
pub fn kind_label(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Text => "Short text",
        FieldKind::LongText => "Long text",
        FieldKind::Integer => "Whole number",
        FieldKind::Decimal => "Decimal number",
        FieldKind::Flag => "Yes / no",
        FieldKind::Choice => "One of a list",
    }
}

/// A suggestion waiting for the designer's yes: fields to add and spellings to merge.
struct Suggestion {
    fields: Vec<FieldDefinition>,
    merges: Vec<KeyMerge>,
    message: String,
}

#[derive(Default)]
pub struct FieldsTab {
    keys: StableKeys,
    selected: Option<u64>,
    suggestion: Option<Suggestion>,
}

/// The choices typed into the "Choices" box: comma separated, blanks and repeats (ignoring case) dropped.
pub fn parse_choices(text: &str) -> Vec<String> {
    let mut choices: Vec<String> = Vec::new();
    for choice in text.split(',').map(str::trim).filter(|choice| !choice.is_empty()) {
        if !choices.iter().any(|known| known.eq_ignore_ascii_case(choice)) {
            choices.push(choice.to_string());
        }
    }
    choices
}

/// How many cards hold a value under `field`'s key, and the first few values that don't fit its kind.
struct FieldUsage {
    with_value: usize,
    misfits: usize,
    examples: Vec<(String, String)>,
}

fn field_usage(field: &FieldDefinition, model: &EditorModel) -> FieldUsage {
    let mut usage = FieldUsage { with_value: 0, misfits: 0, examples: Vec::new() };
    for card in model.game.cards().iter() {
        let Some(outcome) = field.value_of(card) else { continue };
        usage.with_value += 1;
        if outcome.is_err() {
            usage.misfits += 1;
            if usage.examples.len() < EXAMPLES_SHOWN {
                let value = card
                    .extra_fields
                    .get(&field.key)
                    .and_then(gametable_core::models::value_as_text)
                    .unwrap_or_default();
                usage.examples.push((card.card_title.clone(), value));
            }
        }
    }
    usage
}

/// A key for a new field that no other field uses.
fn unused_key(schema: &[FieldDefinition]) -> String {
    (1..)
        .map(|number| format!("field{number}"))
        .find(|candidate| !schema.iter().any(|field| field.key.eq_ignore_ascii_case(candidate)))
        .expect("an unused key exists")
}

impl FieldsTab {
    /// Selects the field at `index` (the Ctrl+K jump).
    pub fn select_index(&mut self, model: &EditorModel, index: usize) {
        self.keys.sync(model.game.field_schema.len());
        if index < self.keys.len() {
            self.selected = Some(self.keys.key(index));
        }
    }

    fn list_rows(&self, model: &EditorModel) -> Vec<ListRow> {
        model
            .game
            .field_schema
            .iter()
            .enumerate()
            .map(|(index, field)| ListRow {
                key: self.keys.key(index),
                title: if field.label.is_empty() { field.key.clone() } else { field.label.clone() },
                subtitle: format!("{} · {}", field.key, kind_label(field.kind)),
                leading: RowLeading::None,
                badge: None,
                can_duplicate: false,
            })
            .collect()
    }

    fn select_new_field(&mut self, model: &mut EditorModel, field: FieldDefinition) {
        model.game.field_schema.push(field);
        self.keys.sync(model.game.field_schema.len());
        self.selected = Some(self.keys.key(model.game.field_schema.len() - 1));
    }

    fn remove_field(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize) {
        let removed = model.game.field_schema.remove(index);
        self.keys.removed(index);
        let count = model.game.field_schema.len();
        self.selected = (count > 0).then(|| self.keys.key(index.min(count - 1)));
        frame.ui.toast(
            &format!("Removed the field \"{}\". The values on cards are kept. Undo with Ctrl+Z.", removed.label),
            None,
        );
    }

    /// Looks at the cards' extra data and, if it finds fields not yet declared or keys that differ only by
    /// case, holds a suggestion for the designer to confirm.
    fn suggest_from_cards(&mut self, frame: &mut Frame, model: &EditorModel) {
        match FieldsTab::find_suggestion(model) {
            Some(suggestion) => self.suggestion = Some(suggestion),
            None => frame.ui.toast("Every field the cards use is already declared.", None),
        }
    }

    /// What the cards' extra data suggests adding, or `None` when everything is already declared.
    fn find_suggestion(model: &EditorModel) -> Option<Suggestion> {
        let inference = infer_field_schema(model.game.cards());
        let declared = |key: &str| model.game.field_schema.iter().any(|field| field.key.eq_ignore_ascii_case(key));
        let fields: Vec<FieldDefinition> = inference.fields.into_iter().filter(|field| !declared(&field.key)).collect();
        // Only spellings that matter: the merge of a key that is not already declared, or whose variants are still in use.
        let merges: Vec<KeyMerge> = inference.key_merges;
        if fields.is_empty() && merges.is_empty() {
            return None;
        }
        let mut message = String::new();
        if !fields.is_empty() {
            message.push_str(&format!("Add {} field{}:\n", fields.len(), if fields.len() == 1 { "" } else { "s" }));
            for field in fields.iter().take(12) {
                message.push_str(&format!("  {} ({})\n", field.label, kind_label(field.kind).to_lowercase()));
            }
            if fields.len() > 12 {
                message.push_str(&format!("  and {} more\n", fields.len() - 12));
            }
        }
        if !merges.is_empty() {
            message.push_str("\nSpellings that differ only by case will be merged (the most used one wins):\n");
            for merge in merges.iter().take(8) {
                message.push_str(&format!("  {} <- {}\n", merge.canonical, merge.variants.join(", ")));
            }
        }
        Some(Suggestion { fields, merges, message })
    }

    fn show_suggestion(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        let Some(suggestion) = &self.suggestion else { return };
        match frame.confirm_dialog("fd:suggest", "Fields found on the cards", &suggestion.message, "Apply", false) {
            ConfirmResponse::Open => {}
            ConfirmResponse::Cancelled => self.suggestion = None,
            ConfirmResponse::Confirmed => {
                let Some(suggestion) = self.suggestion.take() else { return };
                let message = self.apply_suggestion(model, suggestion);
                frame.ui.toast(&format!("{message} Undo with Ctrl+Z."), None);
            }
        }
    }

    /// Adds the suggested fields and merges the spellings; returns what to tell the designer.
    fn apply_suggestion(&mut self, model: &mut EditorModel, suggestion: Suggestion) -> String {
        let changed_cards = apply_key_merges(model.game.cards_mut(), &suggestion.merges);
        let added = suggestion.fields.len();
        let first_new = model.game.field_schema.len();
        model.game.field_schema.extend(suggestion.fields);
        self.keys.sync(model.game.field_schema.len());
        if added > 0 {
            self.selected = Some(self.keys.key(first_new));
        }
        let mut message = format!("Added {added} field{}.", if added == 1 { "" } else { "s" });
        if changed_cards > 0 {
            message.push_str(&format!(" Merged spellings on {changed_cards} cards."));
        }
        message
    }

    /// Development hook: opens the "Fields found on the cards" suggestion.
    pub fn open_suggestion_for_development(&mut self, model: &EditorModel) {
        self.suggestion = FieldsTab::find_suggestion(model);
    }

    /// Development hook: applies the suggestion without asking.
    pub fn apply_suggestion_for_development(&mut self, model: &mut EditorModel) {
        if let Some(suggestion) = FieldsTab::find_suggestion(model) {
            self.apply_suggestion(model, suggestion);
        }
    }

    fn draw_list(&mut self, frame: &mut Frame, model: &mut EditorModel, rect: Rect) {
        let rows = self.list_rows(model);
        let list = MasterList {
            id: "fd",
            title: "Fields",
            add_label: "Add",
            info: Some(
                "The extra-data fields cards of this game have. A declared field gets the right input on the Cards page, is checked for values that don't fit, and can be used to filter and sort card lists.",
            ),
            rows: &rows,
            selected: self.selected,
            reorderable: true,
            add_disabled: false,
        };
        let mut suggest = false;
        let response = frame.master_list(&list, rect, |frame, x, y, width| {
            let options = ButtonOptions::variant(ButtonVariant::Outlined).icon("auto_fix_high").id("fd:suggest");
            suggest = frame.button("Find fields on the cards", x, y, Some(width), Some(36.0), &options);
            36.0 + 8.0
        });
        if suggest {
            self.suggest_from_cards(frame, model);
        }
        if response.add_clicked {
            let key = unused_key(&model.game.field_schema);
            self.select_new_field(model, FieldDefinition::new(key, FieldKind::Text));
        }
        if let Some(key) = response.clicked {
            self.selected = Some(key);
        }
        if let Some((from, to)) = response.moved {
            move_item(&mut model.game.field_schema, from, to);
            self.keys.moved(from, to);
        }
        if let Some((key, RowAction::Delete)) = response.row_action
            && let Some(index) = self.keys.index_of(key)
        {
            self.remove_field(frame, model, index);
        }
    }

    fn draw_detail(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize, rect: Rect) {
        let palette = frame.palette();
        let key = self.keys.key(index);
        let id = format!("fd:{key}");
        let scroll_id = "fd:detail";
        let offset = frame.begin_scroll(scroll_id, rect.x, rect.y, rect.width, rect.height);
        let (x, width) = (rect.x + PAD, rect.width - 2.0 * PAD);
        let mut row_y = rect.y + PAD - offset;
        let usage = field_usage(&model.game.field_schema[index], model);
        let other_keys: Vec<String> = model
            .game
            .field_schema
            .iter()
            .enumerate()
            .filter(|(position, _)| *position != index)
            .map(|(_, field)| field.key.to_lowercase())
            .collect();
        let total_cards = model.game.cards().len();
        let field = &mut model.game.field_schema[index];

        let title = if field.label.is_empty() { field.key.clone() } else { field.label.clone() };
        let delete = frame.detail_header(&id, x, row_y, width, &title, "Delete");
        row_y += DETAIL_HEADER_HEIGHT;

        let mut layout = FormLayout::new(x, row_y, width, 420.0, 2, 16.0);
        let (card_x, card_y, card_width) = layout.next_card();
        let height =
            frame.form_card(&format!("{id}:field"), card_x, card_y, card_width, Some("Field"), |frame, x, y, width| {
                frame.text_field(
                    &format!("{id}:label"),
                    x,
                    y,
                    width,
                    &mut field.label,
                    &TextFieldOptions::label("Label"),
                );
                let mut used = FIELD_HEIGHT + GAP;
                frame.text_field(
                    &format!("{id}:key"),
                    x,
                    y + used,
                    width,
                    &mut field.key,
                    &TextFieldOptions::label("Key on cards"),
                );
                used += FIELD_HEIGHT + 6.0;
                let key_problem = if field.key.trim().is_empty() {
                    Some("The key can't be blank.")
                } else if other_keys.contains(&field.key.to_lowercase()) {
                    Some("Another field already uses this key.")
                } else {
                    None
                };
                let (note, color) = match key_problem {
                    Some(problem) => (problem, fixed::RED),
                    None => {
                        ("Changing the key moves the values on every card to the new key.", palette.on_surface_variant)
                    }
                };
                frame.text(note, x, y + used, TextOptions::new().width(width).size(12.0).color(color));
                used += frame.text_height(note, width, 12.0, Weight::Regular) + GAP;
                let kinds: Vec<Choice<FieldKind>> =
                    FieldKind::ALL.iter().map(|kind| Choice::new(*kind, kind_label(*kind))).collect();
                field.kind = frame.dropdown(
                    &format!("{id}:kind"),
                    x,
                    y + used,
                    width,
                    &kinds,
                    field.kind,
                    &DropdownOptions::default(),
                );
                used += FIELD_HEIGHT;
                if field.kind == FieldKind::Choice {
                    used += GAP;
                    let state_id = format!("{id}:choicetext");
                    let mut text = match frame.ui.state::<TypedText>(&state_id).0.take() {
                        Some(text) if parse_choices(&text) == field.choices => text,
                        _ => field.choices.join(", "),
                    };
                    let options = TextFieldOptions::label("Choices, separated by commas");
                    frame.text_field(&format!("{id}:choices"), x, y + used, width, &mut text, &options);
                    field.choices = parse_choices(&text);
                    frame.ui.state::<TypedText>(&state_id).0 = Some(text);
                    used += FIELD_HEIGHT;
                }
                used
            });
        layout.finish_card(height);

        let (card_x, card_y, card_width) = layout.next_card();
        let height = frame.form_card(
            &format!("{id}:use"),
            card_x,
            card_y,
            card_width,
            Some("In card lists"),
            |frame, x, y, width| {
                let sortable_kind = field.kind != FieldKind::LongText;
                let filter_options = ToggleOptions::label("Filter card lists by this field");
                field.filterable =
                    frame.checkbox(&format!("{id}:filter"), x + 2.0, y, field.filterable, &filter_options);
                let sort_options = ToggleOptions::label("Sort card lists by this field").disabled(!sortable_kind);
                field.sortable = frame.checkbox(
                    &format!("{id}:sort"),
                    x + 2.0,
                    y + 36.0,
                    field.sortable && sortable_kind,
                    &sort_options,
                );
                let note = if field.is_numeric() {
                    "Numbers sort by size: 2 comes before 10."
                } else {
                    "Text sorts ignoring case. Cards without a value come last."
                };
                frame.text(
                    note,
                    x,
                    y + 78.0,
                    TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant),
                );
                78.0 + frame.text_height(note, width, 12.0, Weight::Regular)
            },
        );
        layout.finish_card(height);

        let (card_x, card_y, card_width) = layout.next_card();
        let height = frame.form_card(
            &format!("{id}:cards"),
            card_x,
            card_y,
            card_width,
            Some("On the cards"),
            |frame, x, y, width| {
                let summary = format!("{} of {} cards have a value.", usage.with_value, total_cards);
                frame.text(&summary, x, y, TextOptions::new().width(width).color(palette.on_surface_variant));
                let mut used = 24.0;
                if usage.misfits > 0 {
                    let warning = format!(
                        "{} value{} don't fit \"{}\":",
                        usage.misfits,
                        if usage.misfits == 1 { "" } else { "s" },
                        kind_label(field.kind).to_lowercase()
                    );
                    frame.text(&warning, x, y + used, TextOptions::new().width(width).color(fixed::ORANGE));
                    used += 22.0;
                    for (card_title, value) in &usage.examples {
                        let line = format!("{card_title}: \"{value}\"");
                        frame.text(
                            &line,
                            x + 8.0,
                            y + used,
                            TextOptions::new().width(width - 8.0).size(13.0).ellipsis(),
                        );
                        used += 20.0;
                    }
                } else if usage.with_value > 0 {
                    frame.text(
                        "Every value fits.",
                        x,
                        y + used,
                        TextOptions::new().width(width).color(palette.on_surface_variant),
                    );
                    used += 22.0;
                }
                used
            },
        );
        layout.finish_card(height);

        row_y = layout.bottom() + PAD;
        frame.end_scroll(scroll_id, row_y + offset - rect.y, &ScrollbarStyle::default());
        if delete {
            self.remove_field(frame, model, index);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        self.keys.sync(model.game.field_schema.len());
        let keys: Vec<u64> = (0..model.game.field_schema.len()).map(|index| self.keys.key(index)).collect();
        clamp_selection(&mut self.selected, &keys);
        let (list_rect, detail_rect) = frame.split_panes("fd", x, y, width, height, LIST_WIDTH);
        frame.ui.push_clip(list_rect.x, list_rect.y, list_rect.width, list_rect.height);
        self.draw_list(frame, model, list_rect);
        frame.ui.pop_clip();
        frame.ui.push_clip(detail_rect.x, detail_rect.y, detail_rect.width, detail_rect.height);
        match self.selected.and_then(|key| self.keys.index_of(key)) {
            Some(index) => self.draw_detail(frame, model, index, detail_rect),
            None => frame.empty_detail(
                detail_rect,
                "No fields declared yet. Add one, or let the editor find them on the cards.",
            ),
        }
        frame.ui.pop_clip();
        self.show_suggestion(frame, model);
    }
}

/// Whether `card` has a value that doesn't fit `field` (used by the Problems page).
pub fn card_has_misfit(field: &FieldDefinition, card: &CardDefinition) -> bool {
    field.value_of(card).is_some_and(|outcome| outcome.is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_split_trimmed_and_deduplicated_ignoring_case() {
        assert_eq!(parse_choices("Common, Rare ,, rare,Epic"), ["Common", "Rare", "Epic"]);
        assert!(parse_choices("  ,  ").is_empty());
    }

    #[test]
    fn a_new_field_gets_a_key_no_other_field_uses() {
        let mut schema =
            vec![FieldDefinition::new("field1", FieldKind::Text), FieldDefinition::new("FIELD2", FieldKind::Text)];
        assert_eq!(unused_key(&schema), "field3");
        schema.clear();
        assert_eq!(unused_key(&schema), "field1");
    }
}
