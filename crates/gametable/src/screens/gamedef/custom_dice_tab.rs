//! The Custom Dice page (a GameTable addition), shown when the game uses custom dice. One list that
//! switches between:
//!
//! - Glyphs: small images used on die faces, each with a short id (`S`), a name (`Sword`)
//!   and whether it takes the die's number colour. Images live in `<game>/_glyphs/`.
//! - Dice: the game's dice, each with a name, a size (d4 to d20), a colour (the player's or
//!   a fixed one) and its faces written as text, e.g. `1S, 1C, 1S 1C, 2S 1C, 0, +2S`, `XS` or
//!   `2S ^1C` (a cost).

use gametable_core::models::{
    CUSTOM_DIE_SIDES, CustomDie, CustomDieColor, CustomGlyph, DieFaceContent, FaceError, glyph_id_problem,
};
use gametable_core::uuid::new_v4_uuid;

use crate::app::Frame;
use crate::data::file_system::join_path;
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::common::{FIELD_HEIGHT, GAP, PAD, StableKeys};
use crate::screens::token_choosers::{ChooserResponse, TokenChooser};
use crate::table::dice::face_art::{CustomDieArt, FaceArt, GLYPHS_FOLDER};
use crate::table::dice::render::draw_die;
use crate::table::dice::shapes::DieShape;
use crate::table::dice::tray::{DiePose, rotation_showing_face};
use crate::ui::components::argb_color;
use crate::ui::components::move_item;
use crate::ui::context::{Rect, RegionOptions};
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::master_detail::{
    DETAIL_HEADER_HEIGHT, FormLayout, ListRow, MasterList, MasterListResponse, RowAction, RowLeading,
};
use crate::ui::panel::clamp_selection;
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::Weight;
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice, IconButtonOptions, ScrollbarStyle};

const LIST_WIDTH: f32 = 300.0;
/// A die's fixed colour when "Fixed colour" is first picked.
const FIRST_FIXED_DIE_COLOR: u32 = 0xFFD32F2F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Glyphs,
    Dice,
}

/// A glyph's image on disk, if it has one.
pub fn glyph_image_path(folder: &str, glyph: &CustomGlyph) -> Option<String> {
    glyph.image_path.as_deref().map(|file| join_path(&[folder, GLYPHS_FOLDER, file]))
}

#[derive(Default)]
pub struct CustomDiceTab {
    mode: Mode,
    glyph_keys: StableKeys,
    selected_glyph: Option<u64>,
    die_keys: StableKeys,
    selected_die: Option<u64>,
    /// Picking an image for the glyph with this key.
    chooser: Option<(TokenChooser, u64)>,
}

impl CustomDiceTab {
    /// Selects a glyph or a die (the Ctrl+K jump).
    pub fn select_index(&mut self, model: &EditorModel, glyph: bool, index: usize) {
        self.glyph_keys.sync(model.game.custom_glyphs.len());
        self.die_keys.sync(model.game.custom_dice.len());
        if glyph && index < self.glyph_keys.len() {
            self.mode = Mode::Glyphs;
            self.selected_glyph = Some(self.glyph_keys.key(index));
        } else if !glyph && index < self.die_keys.len() {
            self.mode = Mode::Dice;
            self.selected_die = Some(self.die_keys.key(index));
        }
    }

    /// Development hook: the Dice list with the first die selected.
    pub fn show_dice_for_development(&mut self, model: &EditorModel) {
        self.mode = Mode::Dice;
        self.die_keys.sync(model.game.custom_dice.len());
        if !model.game.custom_dice.is_empty() {
            self.selected_die = Some(self.die_keys.key(0));
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        self.glyph_keys.sync(model.game.custom_glyphs.len());
        self.die_keys.sync(model.game.custom_dice.len());
        let glyph_keys: Vec<u64> = (0..self.glyph_keys.len()).map(|index| self.glyph_keys.key(index)).collect();
        clamp_selection(&mut self.selected_glyph, &glyph_keys);
        let die_keys: Vec<u64> = (0..self.die_keys.len()).map(|index| self.die_keys.key(index)).collect();
        clamp_selection(&mut self.selected_die, &die_keys);

        let (list_rect, detail_rect) = frame.split_panes("cd", x, y, width, height, LIST_WIDTH);
        frame.ui.push_clip(list_rect.x, list_rect.y, list_rect.width, list_rect.height);
        self.draw_list(frame, model, list_rect);
        frame.ui.pop_clip();
        frame.ui.push_clip(detail_rect.x, detail_rect.y, detail_rect.width, detail_rect.height);
        match self.mode {
            Mode::Glyphs => match self.selected_glyph.and_then(|key| self.glyph_keys.index_of(key)) {
                Some(index) => self.draw_glyph_detail(frame, model, index, detail_rect),
                None => frame.empty_detail(detail_rect, "Add a glyph to get started"),
            },
            Mode::Dice => match self.selected_die.and_then(|key| self.die_keys.index_of(key)) {
                Some(index) => self.draw_die_detail(frame, model, index, detail_rect),
                None => frame.empty_detail(detail_rect, "Add a die to get started"),
            },
        }
        frame.ui.pop_clip();
        self.show_chooser(frame, model);
    }

    /// The list of glyphs or of dice, with a switch between the two under its header.
    fn draw_list(&mut self, frame: &mut Frame, model: &mut EditorModel, rect: Rect) {
        let glyphs = model.game.custom_glyphs.clone();
        let rows: Vec<ListRow> = match self.mode {
            Mode::Glyphs => glyphs
                .iter()
                .enumerate()
                .map(|(index, glyph)| ListRow {
                    key: self.glyph_keys.key(index),
                    title: glyph.name.clone(),
                    subtitle: format!("Id: {}{}", glyph.glyph_id, if glyph.colorable { "  ·  colorable" } else { "" }),
                    leading: RowLeading::Image(glyph_image_path(&model.folder_path, glyph)),
                    badge: None,
                    can_duplicate: false,
                })
                .collect(),
            Mode::Dice => model
                .game
                .custom_dice
                .iter()
                .enumerate()
                .map(|(index, die)| ListRow {
                    key: self.die_keys.key(index),
                    title: die.name.clone(),
                    subtitle: match die.faces(&glyphs) {
                        Ok(_) => format!("d{}", die.sides),
                        Err(_) => format!("d{}  ·  faces need fixing", die.sides),
                    },
                    leading: RowLeading::Icon("casino"),
                    badge: None,
                    can_duplicate: true,
                })
                .collect(),
        };
        let list = MasterList {
            id: if self.mode == Mode::Glyphs { "cd:glyph" } else { "cd:die" },
            title: if self.mode == Mode::Glyphs { "Glyphs" } else { "Dice" },
            add_label: "Add",
            info: None,
            rows: &rows,
            selected: if self.mode == Mode::Glyphs { self.selected_glyph } else { self.selected_die },
            reorderable: true,
            add_disabled: false,
        };
        let mut mode = self.mode;
        let response = frame.master_list(&list, rect, |frame, x, y, width| {
            let choices = [Choice::new(Mode::Dice, "Dice"), Choice::new(Mode::Glyphs, "Glyphs")];
            mode = frame.segmented("cd:mode", x, y, width, &choices, mode, Some(36.0), false);
            36.0 + 8.0
        });
        self.mode = mode;
        match self.mode {
            Mode::Glyphs => self.handle_glyph_list(frame, model, response),
            Mode::Dice => self.handle_die_list(frame, model, response),
        }
    }

    fn handle_glyph_list(&mut self, frame: &mut Frame, model: &mut EditorModel, response: MasterListResponse) {
        if response.add_clicked {
            let glyphs = &mut model.game.custom_glyphs;
            glyphs.push(CustomGlyph {
                glyph_id: unused_glyph_id(glyphs),
                name: "New Glyph".to_string(),
                image_path: None,
                colorable: true,
            });
            self.glyph_keys.sync(glyphs.len());
            self.selected_glyph = Some(self.glyph_keys.key(glyphs.len() - 1));
        }
        if let Some(key) = response.clicked {
            self.selected_glyph = Some(key);
        }
        if let Some((from, to)) = response.moved {
            move_item(&mut model.game.custom_glyphs, from, to);
            self.glyph_keys.moved(from, to);
        }
        if let Some((key, RowAction::Delete)) = response.row_action
            && let Some(index) = self.glyph_keys.index_of(key)
        {
            self.remove_glyph(frame, model, index);
        }
    }

    fn handle_die_list(&mut self, frame: &mut Frame, model: &mut EditorModel, response: MasterListResponse) {
        if response.add_clicked {
            let die = CustomDie { id: new_v4_uuid(), name: "New Die".to_string(), ..CustomDie::default() };
            self.select_new_die(model, die);
        }
        if let Some(key) = response.clicked {
            self.selected_die = Some(key);
        }
        if let Some((from, to)) = response.moved {
            move_item(&mut model.game.custom_dice, from, to);
            self.die_keys.moved(from, to);
        }
        if let Some((key, action)) = response.row_action
            && let Some(index) = self.die_keys.index_of(key)
        {
            match action {
                RowAction::Duplicate => {
                    let mut copy = model.game.custom_dice[index].clone();
                    copy.id = new_v4_uuid();
                    copy.name = format!("{} Copy", copy.name);
                    self.select_new_die(model, copy);
                }
                RowAction::Delete => self.remove_die(frame, model, index),
            }
        }
    }

    fn select_new_die(&mut self, model: &mut EditorModel, die: CustomDie) {
        model.game.custom_dice.push(die);
        self.die_keys.sync(model.game.custom_dice.len());
        self.selected_die = Some(self.die_keys.key(model.game.custom_dice.len() - 1));
    }

    fn remove_glyph(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize) {
        let removed = model.game.custom_glyphs.remove(index);
        self.glyph_keys.removed(index);
        let count = model.game.custom_glyphs.len();
        self.selected_glyph = (count > 0).then(|| self.glyph_keys.key(index.min(count - 1)));
        let in_use =
            model.game.custom_dice.iter().filter(|die| die.faces_text.contains(removed.glyph_id.as_str())).count();
        let note =
            if in_use > 0 { format!(" {in_use} die/dice still use its id in their faces.") } else { String::new() };
        frame.ui.toast(&format!("Deleted glyph \"{}\".{note} Undo with Ctrl+Z.", removed.name), None);
    }

    /// Removes the die, and takes it off every card that came with it.
    fn remove_die(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize) {
        let removed = model.game.custom_dice.remove(index);
        let mut cards_changed = 0;
        for card in model.game.cards_mut() {
            let before = card.dice.len();
            card.dice.retain(|die_id| *die_id != removed.id);
            if card.dice.len() != before {
                cards_changed += 1;
            }
        }
        self.die_keys.removed(index);
        let count = model.game.custom_dice.len();
        self.selected_die = (count > 0).then(|| self.die_keys.key(index.min(count - 1)));
        let note = if cards_changed > 0 { format!(" It was on {cards_changed} card(s).") } else { String::new() };
        frame.ui.toast(&format!("Deleted die \"{}\".{note} Undo with Ctrl+Z.", removed.name), None);
    }

    fn draw_glyph_detail(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize, rect: Rect) {
        let palette = frame.palette();
        let key = self.glyph_keys.key(index);
        let id = format!("cd:g{key}");
        let scroll_id = "cd:glyphdetail";
        let offset = frame.begin_scroll(scroll_id, rect.x, rect.y, rect.width, rect.height);
        let (x, width) = (rect.x + PAD, rect.width - 2.0 * PAD);
        let mut row_y = rect.y + PAD - offset;
        let folder = model.folder_path.clone();
        let other_ids: Vec<String> = model
            .game
            .custom_glyphs
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, glyph)| glyph.glyph_id.clone())
            .collect();
        let glyph = &mut model.game.custom_glyphs[index];

        let title = if glyph.name.is_empty() { "(unnamed glyph)".to_string() } else { glyph.name.clone() };
        let delete = frame.detail_header(&id, x, row_y, width, &title, "Delete");
        row_y += DETAIL_HEADER_HEIGHT;

        let mut layout = FormLayout::new(x, row_y, width, 440.0, 2, 16.0);
        let (card_x, card_y, card_width) = layout.next_card();
        let height = frame.form_card(&format!("{id}:glyph"), card_x, card_y, card_width, Some("Glyph"), |frame, x, y, width| {
            let problem = glyph_id_problem(&glyph.glyph_id)
                .or_else(|| other_ids.contains(&glyph.glyph_id).then_some("Another glyph has this id"));
            let options = TextFieldOptions { max_length: Some(5), error: problem, ..TextFieldOptions::label("Glyph ID") };
            frame.text_field(&format!("{id}:glyphid"), x, y, width, &mut glyph.glyph_id, &options);
            let mut used = FIELD_HEIGHT + if problem.is_some() { 20.0 } else { 0.0 } + 4.0;
            let help = "Used in die faces, e.g. \"2S\" is two of the glyph \"S\". Up to 5 characters; can't start with a \
                        digit, +, - or ^.";
            hint_wrapped(frame, help, x, y + used, width);
            used += frame.text_height(help, width, 12.0, Weight::Regular) + GAP;

            frame.text_field(&format!("{id}:name"), x, y + used, width, &mut glyph.name, &TextFieldOptions::label("Name"));
            used += FIELD_HEIGHT + 4.0;
            let help = "What it stands for, e.g. \"Sword\". Shown in the game log when dice are rolled.";
            hint_wrapped(frame, help, x, y + used, width);
            used += frame.text_height(help, width, 12.0, Weight::Regular) + GAP;

            let help = "Draw every visible pixel in the die's number colour. Turn off for glyphs with their own colours.";
            let (colorable, toggle_height) = frame.toggle_row(
                &format!("{id}:colorable"),
                "Colorable",
                Some(help),
                x,
                y + used,
                width,
                glyph.colorable,
                false,
            );
            glyph.colorable = colorable;
            used + toggle_height
        });
        layout.finish_card(height);

        let (card_x, card_y, card_width) = layout.next_card();
        let chooser = &mut self.chooser;
        let height =
            frame.form_card(&format!("{id}:image"), card_x, card_y, card_width, Some("Image"), |frame, x, y, width| {
                let big = 96.0;
                let region = frame.ui.region(
                    &format!("{id}:img"),
                    x,
                    y,
                    big,
                    big,
                    RegionOptions::hand().with_tooltip(Some("Choose Glyph Image...")),
                );
                let path = glyph_image_path(&folder, glyph);
                frame.image_preview_box(path.as_deref(), x, y, big, big);
                let choose_id = format!("{id}:choose");
                let choose_options = ButtonOptions::variant(ButtonVariant::Outlined).id(&choose_id);
                let choose_clicked =
                    frame.button("Choose image...", x + big + 12.0, y, None, Some(36.0), &choose_options);
                let color = if glyph.image_path.is_some() { palette.on_surface } else { palette.on_surface_variant };
                let options =
                    TextOptions::new().width(width - big - 12.0).middle_of(big - 44.0).ellipsis().color(color);
                frame.text(glyph.image_path.as_deref().unwrap_or("(no image)"), x + big + 12.0, y + 44.0, options);
                if region.clicked || choose_clicked {
                    let picker =
                        TokenChooser::for_folder(Some(folder.clone()), GLYPHS_FOLDER).with_title("Choose Glyph Image");
                    *chooser = Some((picker, key));
                }
                big
            });
        layout.finish_card(height);
        row_y = layout.bottom() + PAD;
        frame.end_scroll(scroll_id, row_y + offset - rect.y, &ScrollbarStyle::default());
        if delete {
            self.remove_glyph(frame, model, index);
        }
    }

    fn show_chooser(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        let Some((chooser, key)) = &mut self.chooser else { return };
        match chooser.show(frame) {
            ChooserResponse::Open => {}
            ChooserResponse::Cancelled => self.chooser = None,
            ChooserResponse::Picked(file) => {
                let key = *key;
                self.chooser = None;
                if let Some(index) = self.glyph_keys.index_of(key) {
                    model.game.custom_glyphs[index].image_path = Some(file);
                }
            }
        }
    }

    fn draw_die_detail(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize, rect: Rect) {
        let key = self.die_keys.key(index);
        let id = format!("cd:d{key}");
        let scroll_id = "cd:diedetail";
        let offset = frame.begin_scroll(scroll_id, rect.x, rect.y, rect.width, rect.height);
        let (x, width) = (rect.x + PAD, rect.width - 2.0 * PAD);
        let mut row_y = rect.y + PAD - offset;
        let glyphs = model.game.custom_glyphs.clone();
        let game_colors = model.game.game_colors.clone();
        let folder = model.folder_path.clone();
        let die = &mut model.game.custom_dice[index];

        let title = if die.name.is_empty() { "(unnamed die)".to_string() } else { die.name.clone() };
        let delete = frame.detail_header(&id, x, row_y, width, &title, "Delete");
        row_y += DETAIL_HEADER_HEIGHT;

        let mut layout = FormLayout::new(x, row_y, width, 440.0, 2, 16.0);
        let (card_x, card_y, card_width) = layout.next_card();
        let height =
            frame.form_card(&format!("{id}:die"), card_x, card_y, card_width, Some("Die"), |frame, x, y, width| {
                frame.text_field(&format!("{id}:name"), x, y, width, &mut die.name, &TextFieldOptions::label("Name"));
                let mut used = FIELD_HEIGHT + GAP;
                let half_width = (width - GAP) / 2.0;
                let side_choices: Vec<Choice<u32>> =
                    CUSTOM_DIE_SIDES.iter().map(|&sides| Choice::new(sides, format!("d{sides}"))).collect();
                let options = DropdownOptions { label: Some("Sides"), ..DropdownOptions::default() };
                die.sides =
                    frame.dropdown(&format!("{id}:sides"), x, y + used, half_width, &side_choices, die.sides, &options);
                let color_choices = [Choice::new(false, "Player colour"), Choice::new(true, "Fixed colour")];
                let is_fixed = matches!(die.color, CustomDieColor::Fixed(_));
                let options = DropdownOptions { label: Some("Colour"), ..DropdownOptions::default() };
                let wants_fixed = frame.dropdown(
                    &format!("{id}:colormode"),
                    x + half_width + GAP,
                    y + used,
                    half_width,
                    &color_choices,
                    is_fixed,
                    &options,
                );
                used += FIELD_HEIGHT + GAP;
                die.color = match (wants_fixed, die.color) {
                    (false, _) => CustomDieColor::PlayerColor,
                    (true, CustomDieColor::Fixed(color)) => CustomDieColor::Fixed(color),
                    (true, CustomDieColor::PlayerColor) => CustomDieColor::Fixed(FIRST_FIXED_DIE_COLOR),
                };
                if let CustomDieColor::Fixed(color) = die.color {
                    let (picked, field_height) = frame.color_field_with_game_colors(
                        &format!("{id}:color"),
                        x,
                        y + used,
                        half_width,
                        color,
                        Some("Die colour"),
                        None,
                        Some(&game_colors),
                    );
                    die.color = CustomDieColor::Fixed(picked);
                    used += field_height;
                } else {
                    let note = "The die takes the colour of the player who puts it on the table.";
                    hint_wrapped(frame, note, x, y + used, width);
                    used += frame.text_height(note, width, 12.0, Weight::Regular);
                }
                used
            });
        layout.finish_card(height);

        let faces = die.faces(&glyphs);
        let (card_x, card_y, card_width) = layout.next_card();
        let height = frame.form_card(&format!("{id}:faces"), card_x, card_y, card_width, Some("Faces"), |frame, x, y, width| {
            let error_text = faces.as_ref().err().map(FaceError::to_string);
            let area_height = frame.text_area_height(3, None);
            let options = TextFieldOptions { error: error_text.as_deref(), ..TextFieldOptions::label("Faces") };
            frame.text_area(&format!("{id}:faces"), x, y, width, area_height, &mut die.faces_text, &options);
            let mut used = area_height + if error_text.is_some() { 20.0 } else { 0.0 } + 8.0;

            // One click puts a glyph's id at the end of the faces.
            if !glyphs.is_empty() {
                frame.text("Add glyph:", x, y + used, TextOptions::new().middle_of(32.0).size(12.0));
                let mut button_x = x + 74.0;
                for glyph in &glyphs {
                    let label = glyph.glyph_id.clone();
                    let insert_id = format!("{id}:insert:{label}");
                    let options = ButtonOptions::variant(ButtonVariant::Outlined).id(&insert_id);
                    let button_width = frame.button_width(&label, &options).max(40.0);
                    if button_x + button_width > x + width && button_x > x + 74.0 {
                        button_x = x + 74.0;
                        used += 36.0;
                    }
                    if frame.button(&label, button_x, y + used, Some(button_width), Some(32.0), &options) {
                        if !die.faces_text.trim().is_empty() && !die.faces_text.trim_end().ends_with(',') {
                            die.faces_text.push(',');
                        }
                        if !die.faces_text.is_empty() && !die.faces_text.ends_with(' ') {
                            die.faces_text.push(' ');
                        }
                        die.faces_text.push_str(&label);
                    }
                    button_x += button_width + 6.0;
                }
                used += 40.0;
            }
            let help = "One face per comma, e.g. \"1S, 1C, 1S 1C, 2S 1C, 0, +2S\": an amount (+/- allowed, X for a value \
                        the card decides) then a glyph id; several per face; 0 is blank; ^ marks a cost, e.g. \"2S ^1C\".";
            hint_wrapped(frame, help, x, y + used, width);
            used + frame.text_height(help, width, 12.0, Weight::Regular)
        });
        layout.finish_card(height);

        if let Ok(faces) = &faces {
            let (card_x, card_y, card_width) = layout.next_card();
            let height = frame.form_card(
                &format!("{id}:preview"),
                card_x,
                card_y,
                card_width,
                Some("Face preview"),
                |frame, x, y, width| draw_face_previews(frame, die, faces, &glyphs, &folder, x, y, width) - y,
            );
            layout.finish_card(height);
        }
        row_y = layout.bottom() + PAD;
        frame.end_scroll(scroll_id, row_y + offset - rect.y, &ScrollbarStyle::default());
        if delete {
            self.remove_die(frame, model, index);
        }
    }
}

/// The most of one die a card can come with.
pub const MAXIMUM_DICE_PER_CARD: usize = 4;

/// At most this many dice are offered under the card Dice search at once.
const MAXIMUM_DIE_SUGGESTIONS: usize = 50;
const CARD_DIE_ROW_HEIGHT: f32 = 40.0;
const DIE_SEARCH_HEIGHT: f32 = 44.0;

/// The Card View's "Dice" section: a search field that finds the game's dice to add, then a row
/// for each die the card comes with, with its count (1-4) and a remove button. Only the card's
/// own dice are listed, so games with many dice stay short. Returns the height used.
pub fn draw_card_dice(
    frame: &mut Frame,
    id: &str,
    card_dice: &mut Vec<String>,
    dice: &[CustomDie],
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let palette = frame.palette();
    let mut row_y = y;
    frame.text("Dice", x, row_y, TextOptions::new().medium().color(palette.on_surface));
    row_y += 24.0;
    if dice.is_empty() {
        hint(frame, "Add dice on the Custom Dice tab to give them to cards.", x, row_y, width);
        return row_y + 20.0 - y;
    }
    hint(frame, "Dice that come with this card (Spawn Dice on the table).", x, row_y, width);
    row_y += 28.0;

    row_y = draw_die_search(frame, id, card_dice, dice, x, row_y, width) + 8.0;

    let mut dice_on_card = count_dice_on_card(card_dice);
    if dice_on_card.is_empty() {
        hint(frame, "No dice yet: search above to add one.", x, row_y, width);
        return row_y + 20.0 - y;
    }
    let mut changed = false;
    let mut removed_index = None;
    for (index, (die_id, count)) in dice_on_card.iter_mut().enumerate() {
        let label = match dice.iter().find(|die| die.id == *die_id) {
            Some(die) => format!("{}  (d{})", die_display_name(die), die.sides),
            None => format!("{die_id}  (missing die)"),
        };
        let label_options = TextOptions::new().width(width - 180.0).middle_of(CARD_DIE_ROW_HEIGHT).ellipsis();
        frame.text(&label, x, row_y, label_options);

        let fewer_id = format!("{id}:dice:{index}:fewer");
        let fewer = IconButtonOptions::tooltip("Fewer").id(&fewer_id).disabled(*count <= 1);
        if frame.icon_button("remove", x + width - 160.0, row_y, &fewer) {
            *count -= 1;
            changed = true;
        }
        let count_options = TextOptions::new().width(40.0).centered().middle_of(CARD_DIE_ROW_HEIGHT).medium();
        frame.text(&count.to_string(), x + width - 120.0, row_y, count_options);
        let more_id = format!("{id}:dice:{index}:more");
        let more = IconButtonOptions::tooltip("More").id(&more_id).disabled(*count >= MAXIMUM_DICE_PER_CARD);
        if frame.icon_button("add", x + width - 80.0, row_y, &more) {
            *count += 1;
            changed = true;
        }
        let remove_id = format!("{id}:dice:{index}:remove");
        if frame.icon_button(
            "delete_outline",
            x + width - 40.0,
            row_y,
            &IconButtonOptions::tooltip("Remove").id(&remove_id),
        ) {
            removed_index = Some(index);
            changed = true;
        }
        row_y += CARD_DIE_ROW_HEIGHT + 4.0;
    }
    if let Some(index) = removed_index {
        dice_on_card.remove(index);
    }
    if changed {
        *card_dice = dice_on_card.into_iter().flat_map(|(die_id, count)| std::iter::repeat_n(die_id, count)).collect();
    }
    row_y - y
}

/// The "Add a die" field and, while it has focus, the dice that match what is typed (by name or
/// id; all of them when it is empty), leaving out dice the card already has. Picking one adds
/// one of it to the card and closes the suggestions. Returns the y below the field.
fn draw_die_search(
    frame: &mut Frame,
    id: &str,
    card_dice: &mut Vec<String>,
    dice: &[CustomDie],
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let search_id = format!("{id}:dice:search");
    let query_state_id = format!("{search_id}:query");
    let mut query = std::mem::take(frame.ui.state::<String>(&query_state_id));
    let options = TextFieldOptions {
        hint: Some("Search the game's dice by name or id"),
        height: Some(DIE_SEARCH_HEIGHT),
        ..TextFieldOptions::label("Add a die")
    };
    frame.text_field(&search_id, x, y, width, &mut query, &options);
    let below_field = y + DIE_SEARCH_HEIGHT;
    if frame.ui.focus.as_deref() == Some(search_id.as_str()) {
        let matches = dice_matching_search(dice, card_dice, &query);
        let labels: Vec<String> =
            matches.iter().map(|die| format!("{}  (d{}, {})", die_display_name(die), die.sides, die.id)).collect();
        if let Some(index) = frame.suggestion_popup(&search_id, &query, &labels, x, below_field, width) {
            card_dice.push(matches[index].id.clone());
            query.clear();
            // Closes the suggestions so the new die's row shows.
            frame.ui.blur();
        }
    }
    *frame.ui.state::<String>(&query_state_id) = query;
    below_field
}

/// Dice whose name or id contains `query` (ignoring case), names starting with it first, leaving
/// out dice already on the card. At most [`MAXIMUM_DIE_SUGGESTIONS`].
pub fn dice_matching_search<'a>(dice: &'a [CustomDie], card_dice: &[String], query: &str) -> Vec<&'a CustomDie> {
    let query = query.trim().to_lowercase();
    let mut matches: Vec<(bool, &CustomDie)> = dice
        .iter()
        .filter(|die| !card_dice.contains(&die.id))
        .filter_map(|die| {
            let name = die.name.to_lowercase();
            let id = die.id.to_lowercase();
            (query.is_empty() || name.contains(&query) || id.contains(&query)).then(|| (!name.starts_with(&query), die))
        })
        .collect();
    // Stable, so dice keep the game's order within each group.
    matches.sort_by_key(|(starts_later, _)| *starts_later);
    matches.into_iter().take(MAXIMUM_DIE_SUGGESTIONS).map(|(_, die)| die).collect()
}

/// The card's dice as (die id, how many), in the order each first appears.
fn count_dice_on_card(card_dice: &[String]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for die_id in card_dice {
        match counts.iter_mut().find(|(counted_id, _)| counted_id == die_id) {
            Some((_, count)) => *count += 1,
            None => counts.push((die_id.clone(), 1)),
        }
    }
    counts
}

fn die_display_name(die: &CustomDie) -> &str {
    if die.name.is_empty() { "(unnamed die)" } else { die.name.as_str() }
}

/// The colour a player-coloured die is previewed in.
const SAMPLE_PLAYER_COLOR: u32 = 0xFFFB8C00;
const PREVIEW_TILE: f32 = 120.0;

/// A tile per face: the die turned to show that face, with the face in words under it. Returns
/// the y below the tiles.
#[allow(clippy::too_many_arguments)]
fn draw_face_previews(
    frame: &mut Frame,
    die: &CustomDie,
    faces: &[DieFaceContent],
    glyphs: &[CustomGlyph],
    folder: &str,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let palette = frame.palette();
    let (Some(shape), Some(art)) = (DieShape::for_sides(die.sides), CustomDieArt::new(die, glyphs, Some(folder)))
    else {
        return y;
    };
    let color = match die.color {
        CustomDieColor::Fixed(color) => argb_color(color),
        CustomDieColor::PlayerColor => argb_color(SAMPLE_PLAYER_COLOR),
    };
    let caption_height = 20.0;
    let columns = ((width + GAP) / (PREVIEW_TILE + GAP)).floor().max(1.0) as usize;
    let mut bottom = y;
    for (index, face) in faces.iter().enumerate() {
        let (column_index, row_index) = (index % columns, index / columns);
        let tile_x = x + column_index as f32 * (PREVIEW_TILE + GAP);
        let tile_y = y + row_index as f32 * (PREVIEW_TILE + caption_height + GAP);
        frame.fill_rect(tile_x, tile_y, PREVIEW_TILE, PREVIEW_TILE, 12.0, palette.surface_container);
        let face_number = index as u32 + 1;
        let pose = DiePose {
            ground_x: tile_x + PREVIEW_TILE / 2.0,
            ground_y: tile_y + PREVIEW_TILE / 2.0,
            height: 0.0,
            rotation: rotation_showing_face(&shape, face_number, 0.0),
        };
        draw_die(frame, &shape, &pose, PREVIEW_TILE * 0.38, color, 1.0, FaceArt::Custom(&art));
        let caption = format!("{face_number}: {}", face.describe(glyphs));
        let options =
            TextOptions::new().width(PREVIEW_TILE).ellipsis().size(12.0).centered().color(palette.on_surface_variant);
        frame.text(&caption, tile_x, tile_y + PREVIEW_TILE + 2.0, options);
        bottom = tile_y + PREVIEW_TILE + caption_height;
    }
    if die.color == CustomDieColor::PlayerColor {
        let note = "Shown in a sample player colour.";
        hint(frame, note, x, bottom + 4.0, width);
        bottom += 24.0;
    }
    bottom
}

/// The first single letter not already used as a glyph id.
fn unused_glyph_id(glyphs: &[CustomGlyph]) -> String {
    ('A'..='Z')
        .map(String::from)
        .find(|candidate| !glyphs.iter().any(|glyph| glyph.glyph_id == *candidate))
        .unwrap_or_else(|| "G".to_string())
}

fn hint(frame: &mut Frame, text: &str, x: f32, y: f32, width: f32) {
    let palette = frame.palette();
    let options =
        TextOptions::new().width(width).middle_of(20.0).size(12.0).ellipsis().color(palette.on_surface_variant);
    frame.text(text, x, y, options);
}

fn hint_wrapped(frame: &mut Frame, text: &str, x: f32, y: f32, width: f32) {
    let palette = frame.palette();
    frame.text(text, x, y, TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant));
}
