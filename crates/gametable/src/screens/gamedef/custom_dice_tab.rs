//! The Custom Dice tab (a GameTable addition), shown when the game uses custom dice. Two sub-tabs:
//!
//! - Custom Glyphs: small images used on die faces, each with a short id (`S`), a name (`Sword`)
//!   and whether it takes the die's number colour. Images live in `<game>/_glyphs/`.
//! - Dice Editor: the game's dice, each with a name, a size (d4 to d20), a colour (the player's or
//!   a fixed one) and its faces written as text, e.g. `1S, 1C, 1S 1C, 2S 1C, 0, +2S`, `XS` or
//!   `2S ^1C` (a cost).

use gametable_core::models::{
    CUSTOM_DIE_SIDES, CustomDie, CustomDieColor, CustomGlyph, DieFaceContent, FaceError, glyph_id_problem,
};
use gametable_core::uuid::new_v4_uuid;

use crate::app::Frame;
use crate::data::file_system::join_path;
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::common::{FIELD_HEIGHT, GAP, PAD, StableKeys, column};
use crate::screens::token_choosers::{ChooserResponse, TokenChooser};
use crate::table::dice::face_art::{CustomDieArt, FaceArt, GLYPHS_FOLDER};
use crate::table::dice::render::draw_die;
use crate::table::dice::shapes::DieShape;
use crate::table::dice::tray::{DiePose, rotation_showing_face};
use crate::ui::components::argb_color;
use crate::ui::components::{Reorder, TAB_BAR_HEIGHT, move_item};
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::panel::{Pane, clamp_selection};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::with_alpha;
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice, IconButtonOptions, ScrollbarStyle};

const LIST_WIDTH: f32 = 300.0;
const ROW_HEIGHT: f32 = 56.0;
const THUMB: f32 = 40.0;
const BUTTON_HEIGHT: f32 = 36.0;
/// A die's fixed colour when "Fixed colour" is first picked.
const FIRST_FIXED_DIE_COLOR: u32 = 0xFFD32F2F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SubTab {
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
    sub_tab: SubTab,
    glyph_keys: StableKeys,
    selected_glyph: Option<u64>,
    die_keys: StableKeys,
    selected_die: Option<u64>,
    /// Picking an image for the glyph with this key.
    chooser: Option<(TokenChooser, u64)>,
    pending_glyph_remove: Option<usize>,
    pending_die_remove: Option<usize>,
}

impl CustomDiceTab {
    /// Development hook: the Dice Editor with the first die selected.
    pub fn show_dice_for_development(&mut self, model: &EditorModel) {
        self.sub_tab = SubTab::Dice;
        self.die_keys.sync(model.game.custom_dice.len());
        if !model.game.custom_dice.is_empty() {
            self.selected_die = Some(self.die_keys.key(0));
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let selected_tab = if self.sub_tab == SubTab::Glyphs { 0 } else { 1 };
        let picked = frame.tab_bar("cd:subtab", x, y, width, &["Custom Glyphs", "Dice Editor"], selected_tab);
        self.sub_tab = if picked == 1 { SubTab::Dice } else { SubTab::Glyphs };
        let (body_y, body_height) = (y + TAB_BAR_HEIGHT, height - TAB_BAR_HEIGHT);
        match self.sub_tab {
            SubTab::Glyphs => self.draw_glyphs(frame, model, x, body_y, width, body_height),
            SubTab::Dice => self.draw_dice(frame, model, x, body_y, width, body_height),
        }
        self.show_chooser(frame, model);
    }

    // -- Custom Glyphs --------------------------------------------------------------------------

    fn draw_glyphs(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let count = model.game.custom_glyphs.len();
        self.glyph_keys.sync(count);
        self.pending_glyph_remove = None;
        let keys: Vec<u64> = (0..count).map(|index| self.glyph_keys.key(index)).collect();
        clamp_selection(&mut self.selected_glyph, &keys);
        let selected_index = self.selected_glyph.and_then(|key| self.glyph_keys.index_of(key));
        frame.list_detail(
            x,
            y,
            width,
            height,
            LIST_WIDTH,
            selected_index.is_some(),
            "Add a glyph to get started",
            |frame, pane| match pane {
                Pane::List(rect) => self.draw_glyph_list(frame, model, rect.x, rect.y, rect.width, rect.height),
                Pane::Detail(rect) => {
                    if let Some(index) = selected_index {
                        self.draw_glyph_detail(frame, model, index, rect.x, rect.y, rect.width, rect.height);
                    }
                }
            },
        );
        if let Some(index) = self.pending_glyph_remove.take() {
            model.game.custom_glyphs.remove(index);
            self.glyph_keys.removed(index);
            let count = model.game.custom_glyphs.len();
            self.selected_glyph = (count > 0).then(|| self.glyph_keys.key(index.min(count - 1)));
        }
    }

    fn draw_glyph_list(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        frame.fill_rect(x, y, width, height, 0.0, palette.surface_container);
        let glyphs = &mut model.game.custom_glyphs;
        let (header_height, _) = frame.section_header(
            "cd:glyphlist",
            "Glyphs",
            x + 16.0,
            y + 12.0,
            width - 32.0,
            Some(glyphs.len()),
            None,
            None,
        );
        let button_y = y + 12.0 + header_height + 8.0;
        let add_options = ButtonOptions::variant(ButtonVariant::Tonal).icon("add").id("cd:addglyph");
        if frame.button("Add Glyph", x + 16.0, button_y, Some(width - 32.0), Some(BUTTON_HEIGHT), &add_options) {
            glyphs.push(CustomGlyph {
                glyph_id: unused_glyph_id(glyphs),
                name: "New Glyph".to_string(),
                image_path: None,
                colorable: true,
            });
            self.glyph_keys.sync(glyphs.len());
            self.selected_glyph = Some(self.glyph_keys.key(glyphs.len() - 1));
        }
        let list_y = button_y + BUTTON_HEIGHT + 8.0;
        let offset = frame.begin_scroll("cd:glyphs", x, list_y, width, y + height - list_y);
        let reorder = Reorder::begin(frame, "cd:glyphorder");
        let mut row_y = list_y - offset;
        for (index, glyph) in glyphs.iter().enumerate() {
            let key = self.glyph_keys.key(index);
            let is_selected = self.selected_glyph == Some(key);
            let (row_x, row_width) = (x + 8.0, width - 16.0);
            let region = list_row(frame, &format!("cd:glyph:{key}"), row_x, row_y, row_width, is_selected);
            reorder.handle(frame, index, row_x, row_y + (ROW_HEIGHT - 40.0) / 2.0, row_y, ROW_HEIGHT);
            let image_x = row_x + 40.0 + (ROW_HEIGHT - THUMB) / 2.0;
            let path = glyph_image_path(&model.folder_path, glyph);
            frame.image_preview_box(path.as_deref(), image_x, row_y + (ROW_HEIGHT - THUMB) / 2.0, THUMB, THUMB);
            let name = if glyph.name.is_empty() { "(unnamed glyph)" } else { glyph.name.as_str() };
            let detail = format!("Id: {}{}", glyph.glyph_id, if glyph.colorable { "  ·  colorable" } else { "" });
            row_texts(frame, name, &detail, image_x + THUMB + 12.0, row_x + row_width - 8.0, row_y, is_selected);
            if region {
                self.selected_glyph = Some(key);
                frame.ui.blur();
            }
            row_y += ROW_HEIGHT + 2.0;
        }
        if let Some((from, to)) = reorder.finish(frame, x + 8.0, width - 16.0) {
            move_item(glyphs, from, to);
            self.glyph_keys.moved(from, to);
        }
        frame.end_scroll("cd:glyphs", glyphs.len() as f32 * (ROW_HEIGHT + 2.0) + 12.0, &ScrollbarStyle::default());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_glyph_detail(
        &mut self,
        frame: &mut Frame,
        model: &mut EditorModel,
        index: usize,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let palette = frame.palette();
        let key = self.glyph_keys.key(index);
        let id = format!("cd:g{key}");
        let offset = frame.begin_scroll("cd:glyphdetail", x, y, width, height);
        let (column_x, column_width) = column(x, width);
        let mut row_y = y + PAD - offset;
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
        if detail_title(frame, &title, "Delete Glyph", &format!("{id}:del"), column_x, row_y, column_width) {
            self.pending_glyph_remove = Some(index);
        }
        row_y += 40.0 + 16.0;

        let problem = glyph_id_problem(&glyph.glyph_id)
            .or_else(|| other_ids.contains(&glyph.glyph_id).then_some("Another glyph has this id"));
        let options = TextFieldOptions { max_length: Some(5), error: problem, ..TextFieldOptions::label("Glyph ID") };
        frame.text_field(&format!("{id}:glyphid"), column_x, row_y, column_width, &mut glyph.glyph_id, &options);
        row_y += FIELD_HEIGHT + if problem.is_some() { 20.0 } else { 0.0 } + 4.0;
        hint(
            frame,
            "Used in die faces, e.g. \"2S\" is two of the glyph \"S\". Up to 5 characters; can't start with a digit, +, - or ^.",
            column_x,
            row_y,
            column_width,
        );
        row_y += 20.0 + GAP;

        frame.text_field(
            &format!("{id}:name"),
            column_x,
            row_y,
            column_width,
            &mut glyph.name,
            &TextFieldOptions::label("Name"),
        );
        row_y += FIELD_HEIGHT + 4.0;
        hint(
            frame,
            "What it stands for, e.g. \"Sword\". Shown in the game log when dice are rolled.",
            column_x,
            row_y,
            column_width,
        );
        row_y += 20.0 + GAP;

        let help = "Draw every visible pixel in the die's number colour. Turn off for glyphs with their own colours.";
        let (colorable, toggle_height) = frame.toggle_row(
            &format!("{id}:colorable"),
            "Colorable",
            Some(help),
            column_x,
            row_y,
            column_width,
            glyph.colorable,
            false,
        );
        glyph.colorable = colorable;
        row_y += toggle_height + GAP;

        let big = 96.0;
        let region = frame.ui.region(
            &format!("{id}:img"),
            column_x,
            row_y,
            big,
            big,
            RegionOptions::hand().with_tooltip(Some("Choose Glyph Image...")),
        );
        let path = glyph_image_path(&folder, glyph);
        frame.image_preview_box(path.as_deref(), column_x, row_y, big, big);
        if region.clicked {
            let chooser =
                TokenChooser::for_folder(Some(folder.clone()), GLYPHS_FOLDER).with_title("Choose Glyph Image");
            self.chooser = Some((chooser, key));
        }
        let color = if glyph.image_path.is_some() { palette.on_surface } else { palette.on_surface_variant };
        let options = TextOptions::new().width(column_width - big - 12.0).middle_of(big).ellipsis().color(color);
        frame.text(glyph.image_path.as_deref().unwrap_or("(no image)"), column_x + big + 12.0, row_y, options);
        row_y += big + PAD;
        frame.end_scroll("cd:glyphdetail", row_y + offset - y, &ScrollbarStyle::default());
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

    // -- Dice Editor ----------------------------------------------------------------------------

    fn draw_dice(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let count = model.game.custom_dice.len();
        self.die_keys.sync(count);
        self.pending_die_remove = None;
        let keys: Vec<u64> = (0..count).map(|index| self.die_keys.key(index)).collect();
        clamp_selection(&mut self.selected_die, &keys);
        let selected_index = self.selected_die.and_then(|key| self.die_keys.index_of(key));
        frame.list_detail(
            x,
            y,
            width,
            height,
            LIST_WIDTH,
            selected_index.is_some(),
            "Add a die to get started",
            |frame, pane| match pane {
                Pane::List(rect) => self.draw_die_list(frame, model, rect.x, rect.y, rect.width, rect.height),
                Pane::Detail(rect) => {
                    if let Some(index) = selected_index {
                        self.draw_die_detail(frame, model, index, rect.x, rect.y, rect.width, rect.height);
                    }
                }
            },
        );
        if let Some(index) = self.pending_die_remove.take() {
            let removed = model.game.custom_dice.remove(index);
            // Cards no longer come with a die that's gone.
            for card in model.game.cards_mut() {
                card.dice.retain(|die_id| *die_id != removed.id);
            }
            self.die_keys.removed(index);
            let count = model.game.custom_dice.len();
            self.selected_die = (count > 0).then(|| self.die_keys.key(index.min(count - 1)));
        }
    }

    fn draw_die_list(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        frame.fill_rect(x, y, width, height, 0.0, palette.surface_container);
        let glyphs = model.game.custom_glyphs.clone();
        let dice = &mut model.game.custom_dice;
        let (header_height, _) =
            frame.section_header("cd:dielist", "Dice", x + 16.0, y + 12.0, width - 32.0, Some(dice.len()), None, None);
        let button_y = y + 12.0 + header_height + 8.0;
        let add_options = ButtonOptions::variant(ButtonVariant::Tonal).icon("add").id("cd:adddie");
        if frame.button("Add Die", x + 16.0, button_y, Some(width - 32.0), Some(BUTTON_HEIGHT), &add_options) {
            dice.push(CustomDie { id: new_v4_uuid(), name: "New Die".to_string(), ..CustomDie::default() });
            self.die_keys.sync(dice.len());
            self.selected_die = Some(self.die_keys.key(dice.len() - 1));
        }
        let list_y = button_y + BUTTON_HEIGHT + 8.0;
        let offset = frame.begin_scroll("cd:dice", x, list_y, width, y + height - list_y);
        let reorder = Reorder::begin(frame, "cd:dieorder");
        let mut row_y = list_y - offset;
        for (index, die) in dice.iter().enumerate() {
            let key = self.die_keys.key(index);
            let is_selected = self.selected_die == Some(key);
            let (row_x, row_width) = (x + 8.0, width - 16.0);
            let region = list_row(frame, &format!("cd:die:{key}"), row_x, row_y, row_width, is_selected);
            reorder.handle(frame, index, row_x, row_y + (ROW_HEIGHT - 40.0) / 2.0, row_y, ROW_HEIGHT);
            let name = if die.name.is_empty() { "(unnamed die)" } else { die.name.as_str() };
            let detail = match die.faces(&glyphs) {
                Ok(_) => format!("d{}", die.sides),
                Err(_) => format!("d{}  ·  faces need fixing", die.sides),
            };
            row_texts(frame, name, &detail, row_x + 52.0, row_x + row_width - 8.0, row_y, is_selected);
            if region {
                self.selected_die = Some(key);
                frame.ui.blur();
            }
            row_y += ROW_HEIGHT + 2.0;
        }
        if let Some((from, to)) = reorder.finish(frame, x + 8.0, width - 16.0) {
            move_item(dice, from, to);
            self.die_keys.moved(from, to);
        }
        frame.end_scroll("cd:dice", dice.len() as f32 * (ROW_HEIGHT + 2.0) + 12.0, &ScrollbarStyle::default());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_die_detail(
        &mut self,
        frame: &mut Frame,
        model: &mut EditorModel,
        index: usize,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let key = self.die_keys.key(index);
        let id = format!("cd:d{key}");
        let offset = frame.begin_scroll("cd:diedetail", x, y, width, height);
        let (column_x, column_width) = column(x, width);
        let mut row_y = y + PAD - offset;
        let glyphs = model.game.custom_glyphs.clone();
        let game_colors = model.game.game_colors.clone();
        let die = &mut model.game.custom_dice[index];

        let title = if die.name.is_empty() { "(unnamed die)".to_string() } else { die.name.clone() };
        if detail_title(frame, &title, "Delete Die", &format!("{id}:del"), column_x, row_y, column_width) {
            self.pending_die_remove = Some(index);
        }
        row_y += 40.0 + 16.0;

        frame.text_field(
            &format!("{id}:name"),
            column_x,
            row_y,
            column_width,
            &mut die.name,
            &TextFieldOptions::label("Name"),
        );
        row_y += FIELD_HEIGHT + GAP;

        let half_width = (column_width - GAP) / 2.0;
        let side_choices: Vec<Choice<u32>> =
            CUSTOM_DIE_SIDES.iter().map(|&sides| Choice::new(sides, format!("d{sides}"))).collect();
        let options = DropdownOptions { label: Some("Sides"), ..DropdownOptions::default() };
        die.sides =
            frame.dropdown(&format!("{id}:sides"), column_x, row_y, half_width, &side_choices, die.sides, &options);
        let color_choices = [Choice::new(false, "Player colour"), Choice::new(true, "Fixed colour")];
        let is_fixed = matches!(die.color, CustomDieColor::Fixed(_));
        let options = DropdownOptions { label: Some("Colour"), ..DropdownOptions::default() };
        let wants_fixed = frame.dropdown(
            &format!("{id}:colormode"),
            column_x + half_width + GAP,
            row_y,
            half_width,
            &color_choices,
            is_fixed,
            &options,
        );
        row_y += FIELD_HEIGHT + GAP;
        die.color = match (wants_fixed, die.color) {
            (false, _) => CustomDieColor::PlayerColor,
            (true, CustomDieColor::Fixed(color)) => CustomDieColor::Fixed(color),
            (true, CustomDieColor::PlayerColor) => CustomDieColor::Fixed(FIRST_FIXED_DIE_COLOR),
        };
        if let CustomDieColor::Fixed(color) = die.color {
            let (picked, field_height) = frame.color_field_with_game_colors(
                &format!("{id}:color"),
                column_x,
                row_y,
                half_width,
                color,
                Some("Die colour"),
                None,
                Some(&game_colors),
            );
            die.color = CustomDieColor::Fixed(picked);
            row_y += field_height + GAP;
        } else {
            hint(
                frame,
                "The die takes the colour of the player who puts it on the table.",
                column_x,
                row_y,
                column_width,
            );
            row_y += 20.0 + GAP;
        }

        let faces = die.faces(&glyphs);
        let error_text = faces.as_ref().err().map(FaceError::to_string);
        let area_height = frame.text_area_height(3, None);
        let options = TextFieldOptions { error: error_text.as_deref(), ..TextFieldOptions::label("Faces") };
        frame.text_area(
            &format!("{id}:faces"),
            column_x,
            row_y,
            column_width,
            area_height,
            &mut die.faces_text,
            &options,
        );
        row_y += area_height + if error_text.is_some() { 20.0 } else { 0.0 } + 4.0;
        let glyph_ids: Vec<&str> = glyphs.iter().map(|glyph| glyph.glyph_id.as_str()).collect();
        let help = format!(
            "One face per comma, e.g. \"1S, 1C, 1S 1C, 2S 1C, 0, +2S\": an amount (+/- allowed, X for a value \
             the card decides) then a glyph id; several per face; 0 is blank; ^ marks a cost, e.g. \"2S ^1C\". \
             Glyphs: {}",
            if glyph_ids.is_empty() {
                "none yet (add them under Custom Glyphs)".to_string()
            } else {
                glyph_ids.join(", ")
            }
        );
        let help_height = frame.text_height(&help, column_width, 12.0, crate::ui::theme::Weight::Regular);
        hint_wrapped(frame, &help, column_x, row_y, column_width);
        row_y += help_height + GAP;

        if let Ok(faces) = &faces {
            let folder = model.folder_path.clone();
            row_y = draw_face_previews(frame, die, faces, &glyphs, &folder, column_x, row_y, column_width);
        }
        row_y += PAD;
        frame.end_scroll("cd:diedetail", row_y + offset - y, &ScrollbarStyle::default());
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

/// A clickable list row with its selected / hover fill. True when clicked.
fn list_row(frame: &mut Frame, id: &str, x: f32, y: f32, width: f32, is_selected: bool) -> bool {
    let palette = frame.palette();
    let region = frame.ui.region(id, x + 40.0, y, width - 40.0, ROW_HEIGHT, RegionOptions::hand());
    if is_selected {
        frame.fill_rect(x, y, width, ROW_HEIGHT, 8.0, palette.secondary_container);
    } else if region.hovered {
        frame.fill_rect(x, y, width, ROW_HEIGHT, 8.0, with_alpha(palette.on_surface, 0.05));
    }
    region.clicked
}

/// A row's name and a smaller second line.
fn row_texts(frame: &mut Frame, name: &str, detail: &str, x: f32, right: f32, y: f32, is_selected: bool) {
    let palette = frame.palette();
    let foreground = if is_selected { palette.on_secondary_container } else { palette.on_surface };
    let mut name_options = TextOptions::new().width(right - x).ellipsis().color(foreground);
    if is_selected {
        name_options = name_options.medium();
    }
    frame.text(name, x, y + 9.0, name_options);
    let options = TextOptions::new().width(right - x).ellipsis().size(12.0).color(palette.on_surface_variant);
    frame.text(detail, x, y + 30.0, options);
}

/// The detail pane's title with a delete button on the right. True when delete was pressed.
fn detail_title(
    frame: &mut Frame,
    title: &str,
    delete_label: &str,
    delete_id: &str,
    x: f32,
    y: f32,
    width: f32,
) -> bool {
    let options = TextOptions::new().size(20.0).medium().middle_of(40.0).width(width - 160.0).ellipsis();
    frame.text(title, x, y, options);
    let delete_options = ButtonOptions::variant(ButtonVariant::Text).icon("delete_outline").id(delete_id);
    let delete_width = frame.button_width(delete_label, &delete_options);
    frame.button(delete_label, x + width - delete_width, y, Some(delete_width), Some(40.0), &delete_options)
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
