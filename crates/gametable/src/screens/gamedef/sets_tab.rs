//! The Sets tab: a reorderable set list and the selected set's settings. "Add Set..." picks a
//! folder of card art: its name becomes the set id (and default name), its images are copied into
//! `<game folder>/<id>/`, and one card is made per image. Port of
//! `src/ui/screens/gamedef/sets_tab.lua` (`widgets/sets_tab.dart`).
//!
//! GameTable addition: before copying, a dialog offers to shrink the art to
//! [`MAX_CARD_ART_HEIGHT`] pixels tall and convert it to WebP, and the copy runs on background
//! threads behind a progress dialog.

use gametable_core::models::{GameDefinition, GameSet, PackSetting};
use gametable_core::tag_match::parse_tag_entry;

use std::collections::HashSet;

use crate::app::Frame;
use crate::data::file_system::join_path;
use crate::data::gamedef_ops::{build_cards_from_image_folder, derive_id_from_folder_path, rarity_tags};
use crate::data::image_resolver::clear_existence_cache;
use crate::data::set_image_import::{
    SetImageImport, SetImageToImport, SetImportOptions, images_to_import, import_problems_message, import_set_image,
    imported_file_names,
};
use crate::graphics::webp;
use crate::screens::file_picker::{FilePicker, FilePickerResponse, PickerMode};
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::card_art_job::CardArtJob;
use crate::screens::gamedef::common::{FIELD_HEIGHT, GAP, PAD, StableKeys, TypedText};
use crate::screens::gamedef::progress_tray::{
    TraySlot, mark_file_job, other_file_job_running, refuse_overlapping_file_job,
};
use crate::screens::gamedef::shrink_card_art_dialog::MAX_CARD_ART_HEIGHT;
use crate::ui::components::move_item;
use crate::ui::context::Rect;
use crate::ui::draw::TextOptions;
use crate::ui::master_detail::{DETAIL_HEADER_HEIGHT, FormLayout, ListRow, MasterList, RowAction, RowLeading};
use crate::ui::overlays::{DialogAction, DialogResponse, DialogSpec};
use crate::ui::panel::clamp_selection;
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{Weight, fixed};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, ScrollbarStyle, ToggleOptions};

const LIST_WIDTH: f32 = 300.0;

/// A picked set folder, waiting for the user to choose how its images are imported.
struct PickedSetFolder {
    source_path: String,
    id: String,
    /// True when the images go into a set the game already has (Add Images...), false for a new set.
    into_existing_set: bool,
}

/// A set whose images are being copied in on background threads.
struct SetBeingAdded {
    source_path: String,
    id: String,
    into_existing_set: bool,
    job: CardArtJob<SetImageToImport, SetImageImport>,
}

/// The import choices, kept for the rest of the session.
#[derive(Default)]
struct ImportChoices {
    shrink_card_art: bool,
    convert_to_webp: bool,
}

#[derive(Default)]
pub struct SetsTab {
    keys: StableKeys,
    selected: Option<u64>,
    pub busy: bool,
    folder_picker: Option<FilePicker>,
    /// The set an open folder picker is choosing images for (Add Images...); `None` while it adds a new set.
    picking_images_for_set: Option<String>,
    picked_folder: Option<PickedSetFolder>,
    import_choices: ImportChoices,
    set_being_added: Option<SetBeingAdded>,
}

fn count_cards_in_set(game: &GameDefinition, set_id: &str) -> usize {
    game.cards().iter().filter(|card| card.set_id.as_deref() == Some(set_id)).count()
}

/// True when some card in the set carries one of the rarity tags.
fn set_has_rarity(game: &GameDefinition, set_id: &str, rarities: &[String]) -> bool {
    game.cards()
        .iter()
        .filter(|card| card.set_id.as_deref() == Some(set_id))
        .any(|card| card.types.iter().any(|entry| rarities.iter().any(|tag| tag == parse_tag_entry(entry).1)))
}

/// `tonumber(text) or 0` for the pack fields (digits and at most one dot).
fn decimal_value(text: &str) -> f64 {
    if text.is_empty() || text == "." { 0.0 } else { text.parse().unwrap_or(0.0) }
}

/// Lua's `tostring` for a pack count.
fn format_count(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 { format!("{}", value as i64) } else { value.to_string() }
}

impl SetsTab {
    /// Selects the item at `index` (the Ctrl+K jump).
    pub fn select_index(&mut self, model: &EditorModel, index: usize) {
        self.keys.sync(model.game.sets.len());
        if index < self.keys.len() {
            self.selected = Some(self.keys.key(index));
        }
    }

    /// `T:update()`: adds the set once its images have all been copied in (or the copy was
    /// cancelled, in which case the images that made it in still get their cards).
    pub fn update(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        let Some(adding) = &mut self.set_being_added else { return };
        if !adding.job.poll() {
            return;
        }
        let Some(mut adding) = self.set_being_added.take() else { return };
        let results = adding.job.take_results();
        let imported_names = imported_file_names(&results);
        let existing: Vec<String> = model.game.cards().iter().map(|card| card.id.clone()).collect();
        // Images already used by a card of this set (when adding to one) don't get a second card.
        let images_in_set: HashSet<String> = if adding.into_existing_set {
            model
                .game
                .cards()
                .iter()
                .filter(|card| card.set_id.as_deref() == Some(adding.id.as_str()))
                .filter_map(|card| card.image_path.clone())
                .collect()
        } else {
            HashSet::new()
        };
        let mut already_there = 0;
        let new_cards: Vec<_> = build_cards_from_image_folder(&adding.source_path, Some(&adding.id), &existing)
            .into_iter()
            .filter_map(|mut card| {
                let imported_name = imported_names.get(card.image_path.as_deref()?)?;
                card.image_path = Some(imported_name.clone());
                if images_in_set.contains(imported_name) {
                    already_there += 1;
                    return None;
                }
                Some(card)
            })
            .collect();
        let added_count = new_cards.len();
        if !adding.into_existing_set {
            model.game.sets.push(GameSet { id: adding.id.clone(), name: adding.id.clone(), pack_settings: Vec::new() });
        }
        model.game.cards_mut().extend(new_cards);
        model.card_keys.sync(model.game.cards().len());
        self.keys.sync(model.game.sets.len());
        if adding.into_existing_set {
            if let Some(index) = model.game.sets.iter().position(|set| set.id == adding.id) {
                self.selected = Some(self.keys.key(index));
            }
            let skipped =
                if already_there > 0 { format!(" ({already_there} already had cards)") } else { String::new() };
            let plural = if added_count == 1 { "" } else { "s" };
            frame.ui.toast(&format!("Added {added_count} card{plural} to \"{}\"{skipped}.", adding.id), None);
        } else {
            self.selected = Some(self.keys.key(model.game.sets.len() - 1));
        }
        clear_existence_cache();
        if let Some((done, total)) = adding.job.stopped_early() {
            frame.ui.toast(&format!("Add Set was cancelled: {done} of {total} images were copied in."), None);
        } else if let Some(problems) = import_problems_message(&results) {
            frame.ui.toast(&format!("Added set \"{}\": {problems}", adding.id), None);
        }
        self.busy = false;
    }

    /// The Add Set progress tray. Drawn on every page, so the job stays visible after the user
    /// leaves the Sets page.
    pub fn show_progress(&mut self, frame: &mut Frame) {
        mark_file_job(frame, "sets", self.set_being_added.is_some());
        if let Some(adding) = &mut self.set_being_added {
            let title = format!("Adding Set \"{}\"", adding.id);
            adding.job.show_progress(frame, TraySlot::AddSet, &title);
        }
    }

    /// Development hook: as if `source_path` had just been picked with "Add Set...".
    pub fn open_import_options_for_development(&mut self, source_path: String) {
        let id = derive_id_from_folder_path(&source_path);
        self.picked_folder = Some(PickedSetFolder { source_path, id, into_existing_set: false });
    }

    /// Development hook: as if `source_path` had just been picked with "Add Images..." on the selected set.
    pub fn open_images_import_for_development(&mut self, model: &EditorModel, source_path: String) {
        self.select_index(model, self.selected.and_then(|key| self.keys.index_of(key)).unwrap_or(0));
        let Some(index) = self.selected.and_then(|key| self.keys.index_of(key)) else { return };
        let id = model.game.sets[index].id.clone();
        self.picked_folder = Some(PickedSetFolder { source_path, id, into_existing_set: true });
    }

    /// Development hook: ticks both import options and clicks "Add Set".
    pub fn add_set_with_every_option_for_development(&mut self, model: &EditorModel) {
        self.import_choices = ImportChoices { shrink_card_art: true, convert_to_webp: true };
        if let Some(picked) = self.picked_folder.take() {
            self.start_adding_set(model, picked);
        }
    }

    /// Starts copying the picked folder's images into `<game folder>/<id>/`.
    fn start_adding_set(&mut self, model: &EditorModel, picked: PickedSetFolder) {
        let options = SetImportOptions {
            max_height: self.import_choices.shrink_card_art.then_some(MAX_CARD_ART_HEIGHT),
            convert_to_webp: self.import_choices.convert_to_webp && webp::is_available(),
        };
        let destination = join_path(&[&model.folder_path, &picked.id]);
        let images = images_to_import(&picked.source_path, &destination, options);
        self.busy = true;
        self.set_being_added = Some(SetBeingAdded {
            source_path: picked.source_path,
            id: picked.id,
            into_existing_set: picked.into_existing_set,
            job: CardArtJob::start(images, "import-set", import_set_image),
        });
    }

    /// The choices offered before a set's images are copied in.
    fn show_import_options(&mut self, frame: &mut Frame, model: &EditorModel) {
        let Some(picked) = &self.picked_folder else { return };
        let (title, confirm_label) = if picked.into_existing_set {
            (format!("Add Images to \"{}\"", picked.id), "Add Images")
        } else {
            (format!("Add Set \"{}\"", picked.id), "Add Set")
        };
        let actions = [DialogAction::text("Cancel"), DialogAction::filled(confirm_label)];
        let spec = DialogSpec { title: Some(&title), width: 460.0, actions: &actions, ..DialogSpec::default() };
        let webp_available = webp::is_available();
        let choices = &mut self.import_choices;
        let response = frame.dialog("st:importoptions", &spec, |frame, x, y, width| {
            let palette = frame.palette();
            let intro = "The folder's images are copied into this game's folder. On the way in, they can also be:";
            let intro_options = TextOptions::new().width(width).color(palette.on_surface_variant);
            frame.text(intro, x, y, intro_options);
            let intro_height = frame.text_height(intro, width, 14.0, Weight::Regular);
            let mut row_y = y + intro_height + 16.0;
            let shrink_label = format!("Shrunk to no taller than {MAX_CARD_ART_HEIGHT} px");
            let shrink_options = ToggleOptions::label(&shrink_label);
            choices.shrink_card_art =
                frame.checkbox("st:import:shrink", x + 2.0, row_y, choices.shrink_card_art, &shrink_options);
            row_y += 36.0;
            let webp_label = if webp_available {
                "Converted to WebP (lossy, quality 90)"
            } else {
                "Converted to WebP (the WebP library isn't available)"
            };
            let webp_options = ToggleOptions::label(webp_label).disabled(!webp_available);
            let convert = choices.convert_to_webp && webp_available;
            choices.convert_to_webp = frame.checkbox("st:import:webp", x + 2.0, row_y, convert, &webp_options);
            row_y += 36.0;
            let note = "The folder you picked is left as it is.";
            let note_options = TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant);
            frame.text(note, x, row_y, note_options);
            let note_height = frame.text_height(note, width, 12.0, Weight::Regular);
            row_y + note_height - y
        });
        match response {
            DialogResponse::Open => {}
            DialogResponse::Action(1) | DialogResponse::Enter => {
                if let Some(picked) = self.picked_folder.take() {
                    self.start_adding_set(model, picked);
                }
            }
            _ => self.picked_folder = None,
        }
    }

    fn draw_list(&mut self, frame: &mut Frame, model: &mut EditorModel, rect: Rect) {
        let mut counts = std::collections::HashMap::<&str, usize>::new();
        for card in model.game.cards() {
            if let Some(set_id) = card.set_id.as_deref() {
                *counts.entry(set_id).or_insert(0) += 1;
            }
        }
        let rows: Vec<ListRow> = model
            .game
            .sets
            .iter()
            .enumerate()
            .map(|(index, set)| {
                let count = counts.get(set.id.as_str()).copied().unwrap_or(0);
                ListRow {
                    key: self.keys.key(index),
                    title: set.name.clone(),
                    subtitle: format!("{} · {count}{}", set.id, if count == 1 { " card" } else { " cards" }),
                    leading: RowLeading::None,
                    badge: None,
                    can_duplicate: false,
                }
            })
            .collect();
        let list = MasterList {
            id: "st",
            title: "Sets",
            add_label: "Add Set...",
            info: Some(
                "Add Set picks a folder of card images: its name becomes the set's ID, its images are copied into \
                 this game's folder, and one card is created per image.",
            ),
            rows: &rows,
            selected: self.selected,
            reorderable: true,
            add_disabled: self.busy,
        };
        let response = frame.master_list(&list, rect, |_, _, _, _| 0.0);
        if response.add_clicked && other_file_job_running(frame, "sets") {
            refuse_overlapping_file_job(frame);
        } else if response.add_clicked {
            self.folder_picker =
                Some(FilePicker::new(frame, PickerMode::Folder, Some("Choose a folder of card images"), None, None));
        }
        if let Some(key) = response.clicked {
            self.selected = Some(key);
        }
        if let Some((from, to)) = response.moved {
            move_item(&mut model.game.sets, from, to);
            self.keys.moved(from, to);
        }
        if let Some((key, RowAction::Delete)) = response.row_action
            && let Some(index) = self.keys.index_of(key)
        {
            self.delete_set(frame, model, index);
        }
    }

    /// Removes the set and its cards from the game (no files are touched, so Undo brings it back).
    fn delete_set(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize) {
        let set = model.game.sets.remove(index);
        self.keys.removed(index);
        let in_set: Vec<bool> =
            model.game.cards().iter().map(|card| card.set_id.as_deref() == Some(set.id.as_str())).collect();
        let removed_cards = in_set.iter().filter(|&&is_in_set| is_in_set).count();
        model.game.cards_mut().retain(|card| card.set_id.as_deref() != Some(set.id.as_str()));
        model.card_keys.retain(|card_index| !in_set[card_index]);
        let count = model.game.sets.len();
        self.selected = (count > 0).then(|| self.keys.key(index.min(count - 1)));
        frame.ui.toast(
            &format!(
                "Deleted set \"{}\" and its {removed_cards} card(s). No files were deleted. Undo with Ctrl+Z.",
                set.name
            ),
            None,
        );
    }

    /// `drawPackRow`: one rarity's chance field. Keeps `pack_settings` free of zero entries; the
    /// typed text is kept apart so a trailing "." isn't clobbered mid-type.
    fn draw_pack_row(frame: &mut Frame, set: &mut GameSet, tag: &str, id: &str, x: f32, y: f32, width: f32) -> f32 {
        let existing = set.pack_settings.iter().position(|setting| setting.tag == tag);
        let current = existing.map_or(0.0, |index| set.pack_settings[index].count);
        let state_id = format!("{id}:text");
        let mut text = match frame.ui.state::<TypedText>(&state_id).0.take() {
            Some(text) if decimal_value(&text) == current => text,
            _ => format_count(current),
        };
        let label_width = 220f32.min(width - 140.0);
        frame.text(tag, x, y, TextOptions::new().width(label_width).middle_of(FIELD_HEIGHT).ellipsis());
        let filter = |candidate: &str| {
            let mut seen_dot = false;
            candidate.chars().all(|character| {
                if character == '.' && !seen_dot {
                    seen_dot = true;
                    true
                } else {
                    character.is_ascii_digit()
                }
            })
        };
        let options = TextFieldOptions { filter: Some(&filter), ..TextFieldOptions::default() };
        frame.text_field(
            &format!("{id}:field"),
            x + label_width + GAP,
            y,
            width - label_width - GAP,
            &mut text,
            &options,
        );
        let value = decimal_value(&text);
        frame.ui.state::<TypedText>(&state_id).0 = Some(text);
        if value != current {
            match existing {
                Some(index) if value == 0.0 => {
                    set.pack_settings.remove(index);
                }
                Some(index) => set.pack_settings[index].count = value,
                None => set.pack_settings.push(PackSetting { tag: tag.to_string(), count: value }),
            }
        }
        FIELD_HEIGHT + 8.0
    }

    fn draw_detail(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize, rect: Rect) {
        let palette = frame.palette();
        let key = self.keys.key(index);
        let id = format!("st:{key}");
        let scroll_id = "st:detail";
        let offset = frame.begin_scroll(scroll_id, rect.x, rect.y, rect.width, rect.height);
        let (x, width) = (rect.x + PAD, rect.width - 2.0 * PAD);
        let mut row_y = rect.y + PAD - offset;
        let set_id = model.game.sets[index].id.clone();
        let count = count_cards_in_set(&model.game, &set_id);
        let rarities = rarity_tags(&model.game.tag_groups);
        let has_rarity = !rarities.is_empty() && set_has_rarity(&model.game, &set_id, &rarities);
        let set = &mut model.game.sets[index];
        let mut add_images = false;

        let title = if set.name.is_empty() { "(unnamed set)".to_string() } else { set.name.clone() };
        let delete = frame.detail_header(&id, x, row_y, width, &title, "Delete");
        row_y += DETAIL_HEADER_HEIGHT;

        let mut layout = FormLayout::new(x, row_y, width, 420.0, 2, 16.0);
        let (card_x, card_y, card_width) = layout.next_card();
        let height =
            frame.form_card(&format!("{id}:set"), card_x, card_y, card_width, Some("Set"), |frame, x, y, width| {
                frame.text_field(
                    &format!("{id}:name"),
                    x,
                    y,
                    width,
                    &mut set.name,
                    &TextFieldOptions::label("Set Name"),
                );
                let mut used = FIELD_HEIGHT + GAP;
                let id_line = format!("ID: {} (from its folder, can't be changed)", set.id);
                let options = TextOptions::new().width(width).color(palette.on_surface_variant);
                frame.text(&id_line, x, y + used, options);
                used += 22.0;
                let count_text = format!("{count}{} in this set", if count == 1 { " card" } else { " cards" });
                let options = TextOptions::new().width(width).color(palette.on_surface_variant);
                frame.text(&count_text, x, y + used, options);
                used += 22.0 + GAP;
                let button_id = format!("{id}:addimages");
                let button_options = ButtonOptions::variant(ButtonVariant::Outlined).icon("image").id(&button_id);
                if frame.button("Add Images...", x, y + used, None, Some(40.0), &button_options) {
                    add_images = true;
                }
                used + 40.0
            });
        layout.finish_card(height);

        let (card_x, card_y, card_width) = layout.next_card();
        let height =
            frame.form_card(&format!("{id}:pack"), card_x, card_y, card_width, Some("Pack settings"), |frame, x, y, width| {
                let intro = "Cards per pack, by rarity. A value of 1 or more guarantees that many cards of that rarity; \
                             a fractional part (0.5, or the .5 in 1.5) is the chance of one more. With no rarities, a \
                             pack is 10 random cards.";
                let options = TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant);
                frame.text(intro, x, y, options);
                let mut used = frame.text_height(intro, width, 12.0, Weight::Regular) + GAP;
                if rarities.is_empty() {
                    let note = "This game has no rarities. Make a tag group named Rarity on the Tags page to set how \
                                many cards of each rarity a pack holds.";
                    frame.text(note, x, y + used, TextOptions::new().width(width));
                    return used + frame.text_height(note, width, 14.0, Weight::Regular);
                }
                if !has_rarity {
                    let note = "None of this set's cards has a rarity tag yet, so these values have no effect.";
                    frame.text(note, x, y + used, TextOptions::new().width(width).color(fixed::ORANGE));
                    used += frame.text_height(note, width, 14.0, Weight::Regular) + GAP;
                }
                for tag in &rarities {
                    used += SetsTab::draw_pack_row(frame, set, tag, &format!("{id}:pack:{tag}"), x, y + used, width);
                }
                used
            });
        layout.finish_card(height);
        row_y = layout.bottom() + PAD;
        frame.end_scroll(scroll_id, row_y + offset - rect.y, &ScrollbarStyle::default());
        if delete {
            self.delete_set(frame, model, index);
        } else if add_images {
            let title = format!("Choose a folder of images for \"{set_id}\"");
            self.folder_picker = Some(FilePicker::new(frame, PickerMode::Folder, Some(&title), None, None));
            self.picking_images_for_set = Some(set_id);
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        self.keys.sync(model.game.sets.len());
        let keys: Vec<u64> = (0..model.game.sets.len()).map(|index| self.keys.key(index)).collect();
        clamp_selection(&mut self.selected, &keys);
        let (list_rect, detail_rect) = frame.split_panes("st", x, y, width, height, LIST_WIDTH);
        frame.ui.push_clip(list_rect.x, list_rect.y, list_rect.width, list_rect.height);
        self.draw_list(frame, model, list_rect);
        frame.ui.pop_clip();
        frame.ui.push_clip(detail_rect.x, detail_rect.y, detail_rect.width, detail_rect.height);
        match self.selected.and_then(|key| self.keys.index_of(key)) {
            Some(index) => self.draw_detail(frame, model, index, detail_rect),
            None => frame.empty_detail(detail_rect, "Add a set to get started"),
        }
        frame.ui.pop_clip();
        self.show_dialogs(frame, model);
    }

    fn show_dialogs(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        if let Some(picker) = &mut self.folder_picker {
            match picker.show(frame) {
                FilePickerResponse::Open => {}
                FilePickerResponse::Cancelled => {
                    self.folder_picker = None;
                    self.picking_images_for_set = None;
                }
                FilePickerResponse::Picked(mut paths) => {
                    self.folder_picker = None;
                    let source_path = paths.remove(0);
                    if let Some(set_id) = self.picking_images_for_set.take() {
                        self.picked_folder = Some(PickedSetFolder { source_path, id: set_id, into_existing_set: true });
                        return self.show_import_options(frame, model);
                    }
                    let id = derive_id_from_folder_path(&source_path);
                    if model.game.sets.iter().any(|set| set.id == id) {
                        frame.ui.toast(&format!("A set named \"{id}\" already exists."), None);
                    } else {
                        self.picked_folder = Some(PickedSetFolder { source_path, id, into_existing_set: false });
                    }
                }
            }
        }
        self.show_import_options(frame, model);
    }
}
