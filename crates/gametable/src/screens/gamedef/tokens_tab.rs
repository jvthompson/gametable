//! The Tokens page: a reorderable list of named token images backed by `game.tokens`. A token's
//! name may carry a `|Type` suffix (e.g. "Daisy Walker|Investigator") that groups it in the Token
//! Widget's type filter at the table; the page edits the name and the type as two fields. Port of
//! `src/ui/screens/gamedef/tokens_tab.lua`.

use std::collections::HashSet;
use std::path::Path;

use gametable_core::models::TokenDefinition;
use gametable_core::uuid::new_v4_uuid;

use crate::app::Frame;
use crate::data::file_system::{
    base_name, join_path, list_files_recursive, lowercase_extension, parent_folder, strip_extension,
};
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::common::{FIELD_HEIGHT, GAP, PAD, StableKeys};
use crate::screens::token_choosers::{ChooserResponse, TokenChooser};
use crate::ui::components::move_item;
use crate::ui::context::{Rect, RegionOptions};
use crate::ui::draw::TextOptions;
use crate::ui::master_detail::{DETAIL_HEADER_HEIGHT, FormLayout, ListRow, MasterList, RowAction, RowLeading};
use crate::ui::panel::clamp_selection;
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::Weight;
use crate::ui::widgets::{ButtonOptions, ButtonVariant, ScrollbarStyle};

const LIST_WIDTH: f32 = 300.0;

/// `T:autoAddTokens()`: a token for every image under `<folder>/_tokens` not already used. A file
/// one folder down is named `"<file>|<folder>"` so the folder becomes its type (deeper files use
/// their own containing folder). Returns how many were added.
pub fn auto_add_tokens(tokens: &mut Vec<TokenDefinition>, folder: &str) -> usize {
    let mut used: HashSet<String> = tokens.iter().filter_map(|token| token.image_path.clone()).collect();
    let mut added = 0;
    for file in list_files_recursive(Path::new(&join_path(&[folder, "_tokens"]))) {
        let relative = file.relative_path;
        if used.contains(&relative)
            || !matches!(lowercase_extension(&relative).as_str(), ".png" | ".jpg" | ".jpeg" | ".webp")
        {
            continue;
        }
        let directory = parent_folder(&relative);
        let token_type = (directory != ".").then(|| base_name(&directory).to_string());
        let stem = strip_extension(base_name(&relative)).to_string();
        let name = match token_type {
            Some(token_type) => format!("{stem}|{token_type}"),
            None => stem,
        };
        tokens.push(TokenDefinition { id: new_v4_uuid(), name, image_path: Some(relative.clone()) });
        used.insert(relative);
        added += 1;
    }
    added
}

#[derive(Default)]
pub struct TokensTab {
    keys: StableKeys,
    selected: Option<u64>,
    chooser: Option<(TokenChooser, u64)>,
}

/// The name and type fields of the selected token, kept while typing. A token's name is stored as
/// `Name|Type`; the page edits the two halves separately.
#[derive(Default)]
struct NameFields {
    display: String,
    type_text: String,
    /// The stored name these fields were made from; a different stored name (an undo) refills them.
    source: Option<String>,
}

/// `Name|Type`, or just `Name` with no type.
fn compose_token_name(display: &str, type_text: &str) -> String {
    let (display, type_text) = (display.trim(), type_text.trim());
    if type_text.is_empty() { display.to_string() } else { format!("{display}|{type_text}") }
}

impl TokensTab {
    /// Selects the item at `index` (the Ctrl+K jump).
    pub fn select_index(&mut self, model: &EditorModel, index: usize) {
        self.keys.sync(model.game.tokens.len());
        if index < self.keys.len() {
            self.selected = Some(self.keys.key(index));
        }
    }

    fn image_path(folder: &str, token: &TokenDefinition) -> Option<String> {
        token.image_path.as_deref().map(|file| join_path(&[folder, "_tokens", file]))
    }

    fn list_rows(&self, model: &EditorModel) -> Vec<ListRow> {
        model
            .game
            .tokens
            .iter()
            .enumerate()
            .map(|(index, token)| ListRow {
                key: self.keys.key(index),
                title: token.display_name().to_string(),
                subtitle: token.token_type().unwrap_or("No type").to_string(),
                leading: RowLeading::Image(TokensTab::image_path(&model.folder_path, token)),
                badge: None,
                can_duplicate: true,
            })
            .collect()
    }

    /// Adds a token at the end of the list and selects it.
    fn select_new_token(&mut self, model: &mut EditorModel, token: TokenDefinition) {
        model.game.tokens.push(token);
        self.keys.sync(model.game.tokens.len());
        self.selected = Some(self.keys.key(model.game.tokens.len() - 1));
    }

    fn remove_token(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize) {
        let removed = model.game.tokens.remove(index);
        self.keys.removed(index);
        let count = model.game.tokens.len();
        self.selected = (count > 0).then(|| self.keys.key(index.min(count - 1)));
        frame.ui.toast(&format!("Deleted \"{}\". Undo with Ctrl+Z.", removed.display_name()), None);
    }

    fn draw_list(&mut self, frame: &mut Frame, model: &mut EditorModel, rect: Rect) {
        let rows = self.list_rows(model);
        let list = MasterList {
            id: "tt",
            title: "Tokens",
            add_label: "Add",
            info: None,
            rows: &rows,
            selected: self.selected,
            reorderable: true,
            add_disabled: false,
        };
        let tokens = &mut model.game.tokens;
        let folder = model.folder_path.clone();
        let keys = &mut self.keys;
        let response = frame.master_list(&list, rect, |frame, x, y, width| {
            let options = ButtonOptions::variant(ButtonVariant::Outlined).icon("upload_file").id("tt:auto");
            if frame.button("Auto-add from _tokens folder", x, y, Some(width), Some(36.0), &options) {
                let added = auto_add_tokens(tokens, &folder);
                keys.sync(tokens.len());
                let message = if added > 0 {
                    format!("{added} token{} added.", if added == 1 { "" } else { "s" })
                } else {
                    "No new images found in the _tokens folder.".to_string()
                };
                frame.ui.toast(&message, None);
            }
            36.0 + 8.0
        });
        if response.add_clicked {
            let token = TokenDefinition { id: new_v4_uuid(), name: "New Token".to_string(), image_path: None };
            self.select_new_token(model, token);
        }
        if let Some(key) = response.clicked {
            self.selected = Some(key);
        }
        if let Some((from, to)) = response.moved {
            move_item(&mut model.game.tokens, from, to);
            self.keys.moved(from, to);
        }
        if let Some((key, action)) = response.row_action
            && let Some(index) = self.keys.index_of(key)
        {
            match action {
                RowAction::Duplicate => {
                    let mut copy = model.game.tokens[index].clone();
                    copy.id = new_v4_uuid();
                    copy.name = format!("{} Copy", copy.name);
                    self.select_new_token(model, copy);
                }
                RowAction::Delete => self.remove_token(frame, model, index),
            }
        }
    }

    fn draw_detail(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize, rect: Rect) {
        let palette = frame.palette();
        let key = self.keys.key(index);
        let id = format!("tt:{key}");
        let scroll_id = "tt:detail";
        let offset = frame.begin_scroll(scroll_id, rect.x, rect.y, rect.width, rect.height);
        let (x, width) = (rect.x + PAD, rect.width - 2.0 * PAD);
        let mut row_y = rect.y + PAD - offset;
        let folder = model.folder_path.clone();
        let token = &mut model.game.tokens[index];

        let title = if token.display_name().is_empty() {
            "(unnamed token)".to_string()
        } else {
            token.display_name().to_string()
        };
        let delete = frame.detail_header(&id, x, row_y, width, &title, "Delete");
        row_y += DETAIL_HEADER_HEIGHT;

        let mut layout = FormLayout::new(x, row_y, width, 440.0, 1, 16.0);
        let (card_x, card_y, card_width) = layout.next_card();
        let chooser = &mut self.chooser;
        let card_height =
            frame.form_card(&format!("{id}:card"), card_x, card_y, card_width, Some("Token"), |frame, x, y, width| {
                let fields_id = format!("{id}:fields");
                let fields = frame.ui.state::<NameFields>(&fields_id);
                if fields.source.as_deref() != Some(token.name.as_str()) {
                    fields.display = token.display_name().to_string();
                    fields.type_text = token.token_type().unwrap_or("").to_string();
                    fields.source = Some(token.name.clone());
                }
                let (mut display, mut type_text) = (fields.display.clone(), fields.type_text.clone());
                let name_field = frame.text_field(
                    &format!("{id}:name"),
                    x,
                    y,
                    width,
                    &mut display,
                    &TextFieldOptions::label("Name"),
                );
                let type_options = TextFieldOptions::label("Type (optional)");
                let type_field = frame.text_field(
                    &format!("{id}:type"),
                    x,
                    y + FIELD_HEIGHT + GAP,
                    width,
                    &mut type_text,
                    &type_options,
                );
                if name_field.changed || type_field.changed {
                    token.name = compose_token_name(&display, &type_text);
                    let fields = frame.ui.state::<NameFields>(&fields_id);
                    fields.display = display;
                    fields.type_text = type_text;
                    fields.source = Some(token.name.clone());
                }
                let mut used = 2.0 * FIELD_HEIGHT + GAP;
                let note = "Tokens with the same type are grouped in the Token Widget's type filter at the table.";
                let options = TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant);
                frame.text(note, x, y + used + 6.0, options);
                used += 6.0 + frame.text_height(note, width, 12.0, Weight::Regular);

                used += GAP + 4.0;
                let big = 96.0;
                let region = frame.ui.region(
                    &format!("{id}:img"),
                    x,
                    y + used,
                    big,
                    big,
                    RegionOptions::hand().with_tooltip(Some("Choose Token Image...")),
                );
                let path = TokensTab::image_path(&folder, token);
                frame.image_preview_box(path.as_deref(), x, y + used, big, big);
                let choose_id = format!("{id}:choose");
                let choose_options = ButtonOptions::variant(ButtonVariant::Outlined).id(&choose_id);
                let choose_clicked =
                    frame.button("Choose image...", x + big + 12.0, y + used, None, Some(36.0), &choose_options);
                let color = if token.image_path.is_some() { palette.on_surface } else { palette.on_surface_variant };
                let options =
                    TextOptions::new().width(width - big - 12.0).middle_of(big - 44.0).ellipsis().color(color);
                frame.text(
                    token.image_path.as_deref().unwrap_or("(no image)"),
                    x + big + 12.0,
                    y + used + 44.0,
                    options,
                );
                if region.clicked || choose_clicked {
                    *chooser = Some((TokenChooser::for_folder(Some(folder.clone()), "_tokens"), key));
                }
                used + big
            });
        layout.finish_card(card_height);
        row_y = layout.bottom() + PAD;
        frame.end_scroll(scroll_id, row_y + offset - rect.y, &ScrollbarStyle::default());
        if delete {
            self.remove_token(frame, model, index);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        self.keys.sync(model.game.tokens.len());
        let keys: Vec<u64> = (0..model.game.tokens.len()).map(|index| self.keys.key(index)).collect();
        clamp_selection(&mut self.selected, &keys);
        let (list_rect, detail_rect) = frame.split_panes("tt", x, y, width, height, LIST_WIDTH);
        frame.ui.push_clip(list_rect.x, list_rect.y, list_rect.width, list_rect.height);
        self.draw_list(frame, model, list_rect);
        frame.ui.pop_clip();
        frame.ui.push_clip(detail_rect.x, detail_rect.y, detail_rect.width, detail_rect.height);
        match self.selected.and_then(|key| self.keys.index_of(key)) {
            Some(index) => self.draw_detail(frame, model, index, detail_rect),
            None => frame.empty_detail(detail_rect, "Add a token to get started"),
        }
        frame.ui.pop_clip();
        if let Some((chooser, key)) = &mut self.chooser {
            match chooser.show(frame) {
                ChooserResponse::Open => {}
                ChooserResponse::Cancelled => self.chooser = None,
                ChooserResponse::Picked(file) => {
                    let key = *key;
                    self.chooser = None;
                    if let Some(index) = self.keys.index_of(key) {
                        model.game.tokens[index].image_path = Some(file);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_add_names_tokens_by_their_folder() {
        let root = std::env::temp_dir().join(format!("gametable_tokens_tab_{}", std::process::id()));
        let tokens_folder = root.join("_tokens");
        std::fs::create_dir_all(tokens_folder.join("Investigator").join("Deep")).unwrap();
        for file in ["Clue.png", "notes.txt", "Investigator/Daisy.jpg", "Investigator/Deep/Roland.webp", "Used.png"] {
            std::fs::write(tokens_folder.join(file), b"x").unwrap();
        }
        let mut tokens =
            vec![TokenDefinition { id: "x".into(), name: "Used".into(), image_path: Some("Used.png".into()) }];
        let added = auto_add_tokens(&mut tokens, root.to_str().unwrap());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(added, 3);
        let names: Vec<(&str, &str)> =
            tokens[1..].iter().map(|token| (token.name.as_str(), token.image_path.as_deref().unwrap())).collect();
        assert_eq!(
            names,
            [
                ("Clue", "Clue.png"),
                ("Daisy|Investigator", "Investigator/Daisy.jpg"),
                ("Roland|Deep", "Investigator/Deep/Roland.webp"),
            ]
        );
        assert_eq!(auto_add_tokens(&mut tokens, "missing folder"), 0);
    }

    #[test]
    fn name_and_type_join_with_a_bar() {
        assert_eq!(compose_token_name("Daisy Walker", "Investigator"), "Daisy Walker|Investigator");
        assert_eq!(compose_token_name(" Clue ", "  "), "Clue");
    }
}
