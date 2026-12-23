//! The Cards tab: three resizable columns -- a filtered pool grid, a large live preview, and the
//! selected card's form (or a bulk form for several). Port of
//! `src/ui/screens/gamedef/card_view_tab.lua` (`widgets/card_view_tab.dart`,
//! `card_detail_panel.dart`). Edits apply straight to the cards.

use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::path::Path;
use std::time::SystemTime;

use gametable_core::card_filters::CardSortOrder;
use gametable_core::json::JsonObject;
use gametable_core::models::{
    CardBackDefinition, CardDefinition, CardList, CardOrientation, GameDefinition, UNIQUE_CARD_BACK_ID,
};
use gametable_core::tag_match::{card_has_tag, encode_tag_entry, remove_tag};

use super::bulk_mix::{BulkSummary, TagPresence};
use gametable_core::uuid::new_v4_uuid;

use crate::app::Frame;
use crate::data::file_system::join_path;
use crate::data::image_dimensions::image_dimensions;
use crate::data::image_resolver::resolve_card_back_image_path;
use crate::data::image_utils::{RotationDirection, rotate_image_file};
use crate::data::settings::keys;
use crate::data::title_suggestion::extra_data::{extra_value_text, typed_extra_value};
use crate::graphics::draw_list::Color;
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::common::{
    FileImport, GAP, ImportResponse, display_card, display_card_backs, orientation_choices,
};
use crate::screens::gamedef::convert_to_webp_dialog::{AppliedConversion, ConvertToWebpFlow, ConvertedCardArt};
use crate::screens::gamedef::custom_dice_tab::draw_card_dice;
use crate::screens::gamedef::extra_data_suggestion_dialogs::SuggestExtraDataFlow;
use crate::screens::gamedef::fields_tab::draw_field_input;
use crate::screens::gamedef::progress_tray::{mark_file_job, other_file_job_running, refuse_overlapping_file_job};
use crate::screens::gamedef::shrink_card_art_dialog::ShrinkCardArtFlow;
use crate::screens::gamedef::title_suggestion_dialogs::SuggestTitleFlow;
use crate::screens::gamedef::usage::card_usage_note;
use crate::table::card_pool_grid::{CardZoom, NAME_LINES, TILE_CARD_HEIGHT, TILE_SCALE, any_card_turned};
use crate::table::card_render::{CARD_HEIGHT, CARD_WIDTH, CardDraw, orientation_turns};
use crate::ui::card_filter_bar::extra_field_names;
use crate::ui::card_filter_bar::{CardFilterState, LeadingButton};
use crate::ui::components::{CHIP_HEIGHT, ChipOptions, Flow, TAB_BAR_HEIGHT};
use crate::ui::context::{Rect, RegionOptions};
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::overlays::{ContextMenu, MenuItem, MenuResponse};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{self, Weight, fixed};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice, IconButtonOptions, ScrollbarStyle};

const MIN_FRACTION: f32 = 0.15;
const DIVIDER: f32 = 9.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum FormTab {
    Main,
    Extra,
}

/// The Extra Data rows of one card: editable keys in order, rebuilt when the card's map
/// changes underneath.
#[derive(Debug, Default)]
struct ExtraRows {
    rows: Vec<(String, String)>,
    source: Option<JsonObject>,
    /// Keys of declared fields the card has no value for: shown as empty inputs, and left out of the card while empty.
    schema_only_keys: HashSet<String>,
    /// The declared field keys the rows were made with; a different list rebuilds them.
    schema_keys: Vec<String>,
}

/// `turnsOf(orientation)`.
fn quarter_turns_of(orientation: CardOrientation) -> i32 {
    match orientation {
        CardOrientation::Right => 1,
        CardOrientation::Left => -1,
        CardOrientation::Portrait => 0,
    }
}

/// An image file's pixel size and how big the file is on disk.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ImageFileInfo {
    /// `None` when the header can't be read.
    dimensions: Option<(u32, u32)>,
    file_bytes: u64,
}

/// "85 KB" below a megabyte (rounded up, so a tiny file isn't "0 KB"), else "1.4 MB".
fn file_size_text(bytes: u64) -> String {
    const KILOBYTE: u64 = 1024;
    const MEGABYTE: u64 = 1024 * 1024;
    if bytes < MEGABYTE {
        format!("{} KB", bytes.div_ceil(KILOBYTE))
    } else {
        format!("{:.1} MB", bytes as f64 / MEGABYTE as f64)
    }
}

/// Image file details for the preview's labels, re-read when a file's modified time changes
/// (after Shrink Card Art, say).
#[derive(Debug, Default)]
struct ImageFileInfoCache {
    info_by_path: HashMap<String, CachedImageFileInfo>,
}

/// A file's modified time when it was read, and what was found then (`None`: no such file).
type CachedImageFileInfo = (Option<SystemTime>, Option<ImageFileInfo>);

impl ImageFileInfoCache {
    fn info_of(&mut self, path: &str) -> Option<ImageFileInfo> {
        let metadata = std::fs::metadata(path).ok().filter(|metadata| metadata.is_file());
        let modified = metadata.as_ref().and_then(|metadata| metadata.modified().ok());
        if let Some((cached_modified, cached_info)) = self.info_by_path.get(path)
            && *cached_modified == modified
            && cached_info.map(|info| info.file_bytes) == metadata.as_ref().map(|metadata| metadata.len())
        {
            return *cached_info;
        }
        let info = metadata.map(|metadata| ImageFileInfo {
            dimensions: image_dimensions(Path::new(path)),
            file_bytes: metadata.len(),
        });
        self.info_by_path.insert(path.to_string(), (modified, info));
        info
    }

    /// "750 × 1050 px · 312 KB" (just the size when the header can't be read), or `None`
    /// without an image file.
    fn label_text(&mut self, path: Option<&str>) -> Option<String> {
        let info = self.info_of(path?)?;
        let size = file_size_text(info.file_bytes);
        Some(match info.dimensions {
            Some((width, height)) => format!("{width} × {height} px · {size}"),
            None => size,
        })
    }
}

/// What the toolbar's Batch tools menu starts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BatchAction {
    SuggestTitles,
    ShrinkCardArt,
    ConvertToWebp,
}

/// What the form's options menu switches.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FormOption {
    DuplicateCard,
    TabNavigatesInsideForm,
    TabFocusesTitle,
}

pub struct CardViewTab {
    filters: CardFilterState,
    /// The cards as they were when the selection was last checked against them.
    cards_checked: CardList,
    /// What the selected cards have in common, for the bulk form: the cards and the selection it was
    /// worked out for, and the answer.
    bulk_summary: Option<(CardList, Vec<usize>, std::sync::Arc<BulkSummary>)>,
    pool_fraction: f32,
    preview_fraction: f32,
    /// Whether the saved pane widths have been read, and whether a drag has changed them since.
    fractions_loaded: bool,
    fractions_dirty: bool,
    form_tab: FormTab,
    tab_navigates_inside_form: bool,
    /// Tab to a card also focuses its title with the text selected.
    tab_focuses_title: bool,
    /// Tag group id -> collapsed.
    hidden_tag_groups: HashSet<String>,
    /// The multi-selection, by card key.
    selected_keys: HashSet<u64>,
    /// The card the next Shift-click ranges from.
    anchor: Option<u64>,
    /// The single selected card.
    selected: Option<u64>,
    import: Option<(FileImport, u64)>,
    batch_menu: Option<ContextMenu<BatchAction>>,
    options_menu: Option<ContextMenu<FormOption>>,
    /// The open "Suggest Title" dialogs.
    suggest_title: Option<SuggestTitleFlow>,
    /// The open "Suggest Extra Data" dialogs.
    suggest_extra_data: Option<SuggestExtraDataFlow>,
    /// The open "Shrink Card Art" dialogs.
    shrink_card_art: Option<ShrinkCardArtFlow>,
    /// The open "Convert to WebP" dialogs.
    convert_to_webp: Option<ConvertToWebpFlow>,
    /// Development hook: open Suggest Title on the next frame.
    open_suggest_title_next_frame: bool,
    /// The card grid's zoom slider (GameTable addition).
    card_zoom: CardZoom,
    /// Split handles: last mouse x while held.
    split_drag: HashMap<&'static str, f32>,
    /// Resolutions and file sizes shown under the preview.
    image_files: ImageFileInfoCache,
}

impl CardViewTab {
    /// Selects the card at `index` in the game's list (the Ctrl+K jump).
    pub fn select_index(&mut self, model: &EditorModel, index: usize) {
        if index < model.game.cards().len() {
            self.select_only(Some(model.card_keys.key(index)));
        }
    }

    pub fn new(game: &GameDefinition) -> CardViewTab {
        CardViewTab {
            filters: CardFilterState::new(game),
            pool_fraction: 0.5,
            preview_fraction: 0.25,
            fractions_loaded: false,
            fractions_dirty: false,
            form_tab: FormTab::Main,
            tab_navigates_inside_form: false,
            tab_focuses_title: false,
            hidden_tag_groups: HashSet::new(),
            selected_keys: HashSet::new(),
            anchor: None,
            selected: None,
            import: None,
            batch_menu: None,
            options_menu: None,
            suggest_title: None,
            suggest_extra_data: None,
            shrink_card_art: None,
            convert_to_webp: None,
            open_suggest_title_next_frame: false,
            card_zoom: CardZoom::new(keys::CARD_VIEW_CARD_ZOOM),
            split_drag: HashMap::new(),
            image_files: ImageFileInfoCache::default(),
            cards_checked: CardList::default(),
            bulk_summary: None,
        }
    }

    /// `T:syncFilters()`: drops filter entries for groups, tags and sets that no longer exist
    /// (they're editable on other tabs) and adds empty ones for new groups.
    fn sync_filters(&mut self, game: &GameDefinition) {
        let filters = &mut self.filters;
        let group_ids: HashSet<&str> = game.tag_groups.iter().map(|group| group.id.as_str()).collect();
        for group in &game.tag_groups {
            for map in [&mut filters.selected, &mut filters.excluded] {
                let tags = map.entry(group.id.clone()).or_default();
                tags.retain(|tag| group.tags.contains(tag));
            }
        }
        filters.selected.retain(|id, _| group_ids.contains(id.as_str()));
        filters.excluded.retain(|id, _| group_ids.contains(id.as_str()));
        filters.sets.retain(|id| game.sets.iter().any(|set| &set.id == id));
        if let Some(key) = &filters.sort_key
            && key != CardSortOrder::BY_SET_KEY
            && key != CardSortOrder::BY_NAME_KEY
            && !group_ids.contains(key.as_str())
            && !game.field_schema.iter().any(|field| field.sortable && CardSortOrder::field_key(&field.key) == *key)
        {
            filters.sort_key = None;
        }
        self.hidden_tag_groups.retain(|id| group_ids.contains(id.as_str()));
    }

    /// The filtered cards as (index, key), in the filter's order.
    fn visible(&self, model: &EditorModel) -> Vec<(usize, u64)> {
        self.filters.visible_indices(&model.game).iter().map(|&index| (index, model.card_keys.key(index))).collect()
    }

    /// Selected cards' indexes, in card list order.
    fn selected_indexes(&self, model: &EditorModel) -> Vec<usize> {
        // A few selected cards are looked up one by one; many are found in one pass over the cards.
        if self.selected_keys.len() <= 8 {
            let mut indexes: Vec<usize> =
                self.selected_keys.iter().filter_map(|&key| model.card_keys.index_of(key)).collect();
            indexes.sort_unstable();
            return indexes;
        }
        (0..model.game.cards().len())
            .filter(|&index| self.selected_keys.contains(&model.card_keys.key(index)))
            .collect()
    }

    /// Development hook: selects the first card.
    pub fn select_first(&mut self, model: &EditorModel) {
        if !model.game.cards().is_empty() {
            self.select_only(Some(model.card_keys.key(0)));
        }
    }

    /// Development hook: selects every card.
    pub fn select_all_for_development(&mut self, model: &EditorModel) {
        self.selected_keys = (0..model.game.cards().len()).map(|index| model.card_keys.key(index)).collect();
        self.anchor = self.selected_keys.iter().next().copied();
    }

    /// The pane widths the user last chose, kept in the app settings.
    fn restore_pane_widths(&mut self, frame: &mut Frame) {
        if std::mem::replace(&mut self.fractions_loaded, true) {
            return;
        }
        let pool = frame.settings.number("ui_cards_pool_fraction").map(|value| value as f32);
        let preview = frame.settings.number("ui_cards_preview_fraction").map(|value| value as f32);
        if let (Some(pool), Some(preview)) = (pool, preview)
            && pool >= MIN_FRACTION
            && preview >= MIN_FRACTION
            && pool + preview <= 1.0 - MIN_FRACTION
        {
            self.pool_fraction = pool;
            self.preview_fraction = preview;
        }
    }

    /// Writes the pane widths once a drag has finished.
    fn remember_pane_widths(&mut self, frame: &mut Frame) {
        if self.fractions_dirty && !frame.ui.mouse_down(1) {
            self.fractions_dirty = false;
            frame.settings.set("ui_cards_pool_fraction", f64::from(self.pool_fraction));
            frame.settings.set("ui_cards_preview_fraction", f64::from(self.preview_fraction));
        }
    }

    /// `T:selectOnly(card)`.
    fn select_only(&mut self, key: Option<u64>) {
        self.selected_keys = key.into_iter().collect();
        self.anchor = key;
        self.selected = key;
    }

    /// Shift-click ranges, Ctrl-click toggles, a plain click replaces the selection.
    fn handle_card_click(&mut self, frame: &Frame, key: u64, visible: &[(usize, u64)]) {
        let shift = frame.keyboard.shift();
        let ctrl = frame.keyboard.ctrl();
        if shift && let Some(anchor) = self.anchor {
            let anchor_position = visible.iter().position(|&(_, known)| known == anchor);
            let card_position = visible.iter().position(|&(_, known)| known == key);
            if let (Some(first), Some(second)) = (anchor_position, card_position) {
                let (low, high) = (first.min(second), first.max(second));
                self.selected_keys = visible[low..=high].iter().map(|&(_, known)| known).collect();
                self.selected = None;
                // The anchor stays put so repeated Shift-clicks re-range from it.
                return;
            }
        }
        if ctrl {
            if !self.selected_keys.remove(&key) {
                self.selected_keys.insert(key);
            }
            self.anchor = Some(key);
            self.selected = None;
            return;
        }
        self.select_only(Some(key));
    }

    fn select_relative(&mut self, model: &EditorModel, delta: i32) {
        let visible = self.visible(model);
        if visible.is_empty() {
            return;
        }
        let position = self.selected.and_then(|key| visible.iter().position(|&(_, known)| known == key));
        if delta > 0 {
            let next = position.map_or(0, |position| position + 1);
            if next < visible.len() {
                self.select_only(Some(visible[next].1));
            }
        } else if let Some(position) = position
            && position > 0
        {
            self.select_only(Some(visible[position - 1].1));
        }
    }

    /// `T:tabToCard(delta)`: next / previous card; with the title option, its title is focused
    /// with the text selected.
    fn tab_to_card(&mut self, frame: &mut Frame, model: &EditorModel, delta: i32) {
        self.select_relative(model, delta);
        if self.tab_focuses_title
            && let Some(key) = self.selected
        {
            frame.ui.focus_field(&format!("cv:form:{key}:title"), true);
        }
    }

    /// Tab / Shift+Tab with no field focused: next / previous card.
    pub fn key_pressed(&mut self, frame: &mut Frame, model: &EditorModel, key: &str) -> bool {
        if key == "a" && frame.keyboard.ctrl() && frame.ui.focus.is_none() {
            // Every card the filters leave.
            let visible = self.visible(model);
            self.selected_keys = visible.iter().map(|&(_, known)| known).collect();
            self.anchor = visible.first().map(|&(_, known)| known);
            return true;
        }
        if key == "tab" && frame.ui.focus.is_none() {
            let delta = if frame.keyboard.shift() { -1 } else { 1 };
            self.tab_to_card(frame, model, delta);
            return true;
        }
        false
    }

    /// `T:addBlankCard()`: in the filtered set when exactly one set is in play.
    fn add_blank_card(&mut self, model: &mut EditorModel) {
        let candidates: Vec<String> = if self.filters.sets.is_empty() {
            model.game.sets.iter().map(|set| set.id.clone()).collect()
        } else {
            self.filters.sets.iter().cloned().collect()
        };
        let card = CardDefinition {
            set_id: (candidates.len() == 1).then(|| candidates[0].clone()),
            ..CardDefinition::new(new_v4_uuid(), "New Card")
        };
        model.game.cards_mut().push(card);
        model.card_keys.sync(model.game.cards().len());
        let key = model.card_keys.key(model.game.cards().len() - 1);
        self.select_only(Some(key));
    }

    /// A copy right after the card, with its own id and the title marked as a copy.
    fn duplicate_card(&mut self, frame: &mut Frame, model: &mut EditorModel, key: u64) {
        let Some(index) = model.card_keys.index_of(key) else { return };
        let mut copy = model.game.cards()[index].clone();
        copy.id = new_v4_uuid();
        copy.card_title = format!("{} copy", copy.card_title);
        model.game.cards_mut().insert(index + 1, copy);
        model.card_keys.inserted(index + 1);
        self.select_only(Some(model.card_keys.key(index + 1)));
        frame.ui.toast("Duplicated the card. Its image file is shared with the original.", None);
    }

    /// Removes every selected card (the files are kept, so Undo brings them all back).
    fn delete_selected_cards(&mut self, frame: &mut Frame, model: &mut EditorModel, indexes: &[usize]) {
        let doomed: HashSet<usize> = indexes.iter().copied().collect();
        let mut position = 0;
        model.game.cards_mut().retain(|_| {
            let keep = !doomed.contains(&position);
            position += 1;
            keep
        });
        model.card_keys.retain(|index| !doomed.contains(&index));
        self.selected_keys.clear();
        self.anchor = None;
        self.selected = None;
        let count = doomed.len();
        frame.ui.toast(&format!("Deleted {count} cards. The image files are kept. Undo with Ctrl+Z."), None);
    }

    fn delete_card(&mut self, frame: &mut Frame, model: &mut EditorModel, key: u64) {
        let Some(index) = model.card_keys.index_of(key) else { return };
        let usage = card_usage_note(&model.game, &model.game.cards()[index].id);
        let removed = model.game.cards_mut().remove(index);
        frame.ui.toast(
            &format!("Deleted \"{}\".{usage} The image file is kept. Undo with Ctrl+Z.", removed.card_title),
            None,
        );
        model.card_keys.removed(index);
        self.selected_keys.remove(&key);
        if self.anchor == Some(key) {
            self.anchor = None;
        }
        if self.selected == Some(key) {
            self.selected = None;
        }
    }

    // -----------------------------------------------------------------------
    // Pool
    // -----------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn draw_pool(
        &mut self,
        frame: &mut Frame,
        model: &EditorModel,
        display_backs: &[CardBackDefinition],
        visible: &[(usize, u64)],
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let game = &model.game;
        let grid_y = y + 4.0;
        let zoom = self.card_zoom.current(frame.settings);
        let mut clicked = None;
        let has_turned_cards = any_card_turned(visible.iter().map(|&(index, _)| &game.cards()[index]));
        frame.card_pool_grid(
            "cv:pool",
            visible.len(),
            x,
            grid_y,
            width,
            y + height - grid_y,
            12.0,
            zoom,
            has_turned_cards,
            |frame, tile| {
                let (index, key) = visible[tile.index];
                let card = &game.cards()[index];
                let region = frame.ui.region(
                    &format!("cv:card:{key}"),
                    tile.center_x - tile.card_width / 2.0 - 4.0,
                    tile.y - 4.0,
                    tile.card_width + 8.0,
                    tile.card_height + 8.0 + 2.0 + tile.name_height,
                    RegionOptions::hand(),
                );
                let display = display_card(&model.folder_path, card);
                let center_y = tile.card_center_y();
                let draw = CardDraw::new(
                    Some(&display),
                    true,
                    tile.center_x,
                    center_y,
                    display_backs,
                    game.scenario_card_back_id.as_deref(),
                )
                .scale(tile.card_scale)
                .angle(orientation_turns(card.orientation) * 2.0 * PI);
                frame.draw_card(&draw);
                if self.selected_keys.contains(&key) {
                    // Match the card's footprint: turned cards are landscape around the same centre.
                    let turned = orientation_turns(card.orientation) != 0.0;
                    let (box_width, box_height) =
                        if turned { (tile.card_height, tile.card_width) } else { (tile.card_width, tile.card_height) };
                    frame.outline_rect(
                        tile.center_x - box_width / 2.0 - 4.0,
                        center_y - box_height / 2.0 - 4.0,
                        box_width + 8.0,
                        box_height + 8.0,
                        8.0,
                        fixed::BLUE,
                        2.0,
                    );
                }
                frame.text(&card.card_title, tile.x, tile.name_y, tile.name_options());
                if region.clicked {
                    clicked = Some(key);
                }
            },
        );
        if let Some(key) = clicked {
            self.handle_card_click(frame, key, visible);
            frame.ui.blur();
        }
    }

    // -----------------------------------------------------------------------
    // Preview
    // -----------------------------------------------------------------------

    /// `fitCard`: a card as large as fits the box, turned to its orientation.
    #[allow(clippy::too_many_arguments)]
    fn fit_card(
        frame: &mut Frame,
        card: &CardDefinition,
        face_up: bool,
        orientation: CardOrientation,
        backs: &[CardBackDefinition],
        scenario_card_back_id: Option<&str>,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let turned = orientation != CardOrientation::Portrait;
        let (box_width, box_height) = if turned { (CARD_HEIGHT, CARD_WIDTH) } else { (CARD_WIDTH, CARD_HEIGHT) };
        let scale = (width / box_width).min(height / box_height);
        let draw = CardDraw::new(Some(card), face_up, x + width / 2.0, y + height / 2.0, backs, scenario_card_back_id)
            .scale(scale)
            .angle(orientation_turns(orientation) * 2.0 * PI);
        frame.draw_card(&draw);
    }

    /// The front: the image uncropped at its own aspect ratio, or the drawn face without one.
    #[allow(clippy::too_many_arguments)]
    fn draw_front_pane(
        frame: &mut Frame,
        model: &EditorModel,
        backs: &[CardBackDefinition],
        card: &CardDefinition,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        frame.fill_rect(x, y, width, height, 0.0, Color::rgba(0.0, 0.0, 0.0, 0.05));
        let display = display_card(&model.folder_path, card);
        let (inner_x, inner_y, inner_width, inner_height) = (x + 20.0, y + 20.0, width - 40.0, height - 40.0);
        let drawn = frame.image_contain_in_box(
            display.image_path.as_deref(),
            inner_x,
            inner_y,
            inner_width,
            inner_height,
            quarter_turns_of(card.orientation),
            true,
        );
        if drawn.is_none() {
            CardViewTab::fit_card(
                frame,
                &display,
                true,
                card.orientation,
                backs,
                None,
                inner_x,
                inner_y,
                inner_width,
                inner_height,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_back_pane(
        frame: &mut Frame,
        model: &EditorModel,
        backs: &[CardBackDefinition],
        card: &CardDefinition,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        frame.fill_rect(x, y, width, height, 0.0, Color::rgba(0.0, 0.0, 0.0, 0.05));
        let scenario_back = model.game.scenario_card_back_id.as_deref();
        let display = display_card(&model.folder_path, card);
        let orientation = resolve_card_back_image_path(backs, Some(&display), scenario_back).orientation;
        CardViewTab::fit_card(
            frame,
            &display,
            false,
            orientation,
            backs,
            scenario_back,
            x + 20.0,
            y + 20.0,
            width - 40.0,
            height - 40.0,
        );
    }

    /// A count and a non-interactive grid of the selected cards.
    #[allow(clippy::too_many_arguments)]
    fn draw_multi_preview(
        frame: &mut Frame,
        model: &EditorModel,
        backs: &[CardBackDefinition],
        selected: &[usize],
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let palette = frame.palette();
        let options = TextOptions::new().width(width).middle_of(24.0).centered().color(palette.on_surface);
        frame.text(&format!("{} cards selected", selected.len()), x, y, options);
        let game = &model.game;
        let has_turned_cards = any_card_turned(selected.iter().map(|&index| &game.cards()[index]));
        frame.card_pool_grid(
            "cv:multipreview",
            selected.len(),
            x,
            y + 28.0,
            width,
            height - 28.0,
            12.0,
            1.0,
            has_turned_cards,
            |frame, tile| {
                let card = &game.cards()[selected[tile.index]];
                let display = display_card(&model.folder_path, card);
                let draw = CardDraw::new(
                    Some(&display),
                    true,
                    tile.center_x,
                    tile.y + TILE_CARD_HEIGHT / 2.0,
                    backs,
                    game.scenario_card_back_id.as_deref(),
                )
                .scale(TILE_SCALE)
                .angle(orientation_turns(card.orientation) * 2.0 * PI);
                frame.draw_card(&draw);
                let options = TextOptions::new().size(11.0).width(tile.width).centered().max_lines(NAME_LINES as usize);
                frame.text(&card.card_title, tile.x, tile.y + TILE_CARD_HEIGHT + 6.0, options);
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    /// A pair of "Rotate Left" and "Rotate Right" buttons in the card form, in front of the Image
    /// field (the card's image) and of a Unique Card Back (its unique back image): each turns
    /// `image_path` 90° and saves it in place (disabled without a file). Their ids are
    /// `<id_prefix>left` and `<id_prefix>right`. Returns the width they take, gap included.
    fn draw_rotate_image_buttons(
        frame: &mut Frame,
        image_path: Option<String>,
        id_prefix: &str,
        tooltips: [&str; 2],
        x: f32,
        y: f32,
    ) -> f32 {
        let buttons = [
            ("rotate_left", tooltips[0], "left", RotationDirection::CounterClockwise),
            ("rotate_right", tooltips[1], "right", RotationDirection::Clockwise),
        ];
        for (index, (icon, tooltip, id_suffix, direction)) in buttons.into_iter().enumerate() {
            let button_id = format!("{id_prefix}{id_suffix}");
            let options = IconButtonOptions {
                disabled: image_path.is_none(),
                ..IconButtonOptions::tooltip(tooltip).id(&button_id)
            };
            if frame.icon_button(icon, x + index as f32 * 40.0, y + 2.0, &options)
                && let Some(path) = &image_path
            {
                match rotate_image_file(path, direction) {
                    Ok(()) => frame.images.invalidate(path),
                    Err(error) => frame.ui.toast(&format!("Could not rotate the image: {error}"), None),
                }
            }
        }
        2.0 * 40.0 + 4.0
    }

    fn draw_preview(
        &mut self,
        frame: &mut Frame,
        model: &EditorModel,
        backs: &[CardBackDefinition],
        visible: &[(usize, u64)],
        selected: &[usize],
        area: Rect,
    ) {
        let Rect { x, y, width, height } = area;
        if selected.len() > 1 {
            CardViewTab::draw_multi_preview(frame, model, backs, selected, x, y, width, height);
            return;
        }
        let palette = frame.palette();
        let controls_height = 8.0 + 40.0 + 8.0;
        let pane_height = height - controls_height;
        let card =
            self.selected.and_then(|key| model.card_keys.index_of(key)).map(|index| model.game.cards()[index].clone());
        match &card {
            None => {
                let options =
                    TextOptions::new().width(width).middle_of(pane_height).centered().color(palette.on_surface_variant);
                frame.text("Select a card to preview", x, y, options);
            }
            Some(card) => {
                let shows_back = card.card_back_id.is_some()
                    || (card.is_scenario_card && model.game.scenario_card_back_id.is_some());
                let label_height = 8.0 + 16.0;
                let label_options =
                    TextOptions::new().size(12.0).centered().color(palette.on_surface_variant).ellipsis();
                let display = display_card(&model.folder_path, card);
                let front_details = self.image_files.label_text(display.image_path.as_deref());
                if !shows_back {
                    CardViewTab::draw_front_pane(frame, model, backs, card, x, y, width, pane_height - label_height);
                    if let Some(resolution) = &front_details {
                        frame.text(resolution, x, y + pane_height - 16.0, label_options.width(width));
                    }
                } else {
                    let pane_width = (width - 12.0) / 2.0;
                    let scenario_back = model.game.scenario_card_back_id.as_deref();
                    let back_path = resolve_card_back_image_path(backs, Some(&display), scenario_back).path;
                    let back_details = self.image_files.label_text(back_path.as_deref());
                    let with_details = |side: &str, resolution: Option<String>| match resolution {
                        Some(resolution) => format!("{side} · {resolution}"),
                        None => side.to_string(),
                    };
                    CardViewTab::draw_front_pane(
                        frame,
                        model,
                        backs,
                        card,
                        x,
                        y,
                        pane_width,
                        pane_height - label_height,
                    );
                    let options = label_options.width(pane_width);
                    frame.text(&with_details("Front", front_details), x, y + pane_height - 16.0, options);
                    CardViewTab::draw_back_pane(
                        frame,
                        model,
                        backs,
                        card,
                        x + pane_width + 12.0,
                        y,
                        pane_width,
                        pane_height - label_height,
                    );
                    let back_label = with_details("Back", back_details);
                    frame.text(&back_label, x + pane_width + 12.0, y + pane_height - 16.0, options);
                }
            }
        }
        // Previous / position / next.
        let button_y = y + pane_height + 8.0;
        let position = self.selected.and_then(|key| visible.iter().position(|&(_, known)| known == key));
        let can_previous = position.is_some_and(|position| position > 0);
        let can_next = !visible.is_empty() && position.is_none_or(|position| position + 1 < visible.len());
        if frame.icon_button(
            "chevron_left",
            x + 4.0,
            button_y,
            &IconButtonOptions::tooltip("Previous Card").id("cv:prev").disabled(!can_previous),
        ) {
            self.select_relative(model, -1);
        }
        let position_text =
            format!("{} / {}", position.map_or("-".to_string(), |position| (position + 1).to_string()), visible.len());
        let position_width = 56f32.max(frame.text_width(&position_text, 12.0, Weight::Regular) + 12.0);
        let options = TextOptions::new()
            .width(position_width)
            .middle_of(40.0)
            .size(12.0)
            .centered()
            .color(palette.on_surface_variant);
        frame.text(&position_text, x + 44.0, button_y, options);
        if frame.icon_button(
            "chevron_right",
            x + 44.0 + position_width,
            button_y,
            &IconButtonOptions::tooltip("Next Card").id("cv:next").disabled(!can_next),
        ) {
            self.select_relative(model, 1);
        }
    }

    // -----------------------------------------------------------------------
    // Forms
    // -----------------------------------------------------------------------

    fn back_choices(game: &GameDefinition) -> Vec<Choice<Option<String>>> {
        let mut choices = vec![Choice::new(None, "(Default)")];
        choices.extend(game.card_backs.iter().map(|back| Choice::new(Some(back.id.clone()), back.name.clone())));
        choices.push(Choice::new(Some(UNIQUE_CARD_BACK_ID.to_string()), "Unique"));
        choices
    }

    fn set_choices(game: &GameDefinition) -> Vec<Choice<Option<String>>> {
        let mut choices = vec![Choice::new(None, "(none)")];
        choices.extend(game.sets.iter().map(|set| Choice::new(Some(set.id.clone()), set.name.clone())));
        choices
    }

    /// One collapsible chip section per non-empty tag group. `toggle(group name, tag, was_on)` is
    /// called for a clicked chip; `is_on(group name, tag)` decides each chip. Returns the new y.
    #[allow(clippy::too_many_arguments)]
    fn draw_tag_sections(
        &mut self,
        frame: &mut Frame,
        game: &GameDefinition,
        id_prefix: &str,
        is_on: &dyn Fn(&str, &str) -> bool,
        is_partial: &dyn Fn(&str, &str) -> bool,
        toggles: &mut Vec<(String, String, bool)>,
        x: f32,
        mut y: f32,
        width: f32,
    ) -> f32 {
        for group in game.tag_groups.iter().filter(|group| !group.tags.is_empty()) {
            y += GAP;
            let hidden = self.hidden_tag_groups.contains(&group.id);
            let on_count = group.tags.iter().filter(|tag| is_on(&group.name, tag)).count();
            let trailing = (on_count > 0).then(|| format!("{on_count} selected"));
            if frame.collapse_header(
                &format!("{id_prefix}:vis:{}", group.id),
                &group.name,
                x - 4.0,
                y,
                width + 4.0,
                32.0,
                !hidden,
                trailing.as_deref(),
            ) {
                if hidden {
                    self.hidden_tag_groups.remove(&group.id);
                } else {
                    self.hidden_tag_groups.insert(group.id.clone());
                }
            }
            y += 32.0;
            if !hidden {
                y += 6.0;
                let mut flow = Flow::new(x, y, width, CHIP_HEIGHT, 8.0);
                for (tag_index, tag) in group.tags.iter().enumerate() {
                    let selected = is_on(&group.name, tag);
                    // A tag only some of the selected cards have shows a dash instead of a check.
                    let partial = !selected && is_partial(&group.name, tag);
                    let chip_width = frame.chip_width(tag, selected, partial);
                    let (chip_x, chip_y) = flow.place(chip_width);
                    let chip_id = format!("{id_prefix}:tag:{}:{}", group.id, tag_index + 1);
                    let (clicked, _) = frame.chip(
                        tag,
                        chip_x,
                        chip_y,
                        selected,
                        &ChipOptions {
                            id: Some(&chip_id),
                            icon: partial.then_some("remove"),
                            tooltip: partial
                                .then_some("Some of the selected cards have this tag. Click to give it to all."),
                        },
                    );
                    if clicked {
                        toggles.push((group.name.clone(), tag.clone(), selected));
                    }
                }
                y = flow.bottom();
            }
        }
        y
    }

    fn apply_tag_toggles(card: &mut CardDefinition, toggles: &[(String, String, bool)]) {
        for (group, tag, was_on) in toggles {
            if *was_on {
                remove_tag(&mut card.types, group, tag);
            } else if !card_has_tag(&card.types, group, tag) {
                card.types.push(encode_tag_entry(group, tag));
            }
        }
    }

    /// What the selected cards have in common, worked out again only when the cards or the selection change.
    fn bulk_summary(&mut self, model: &EditorModel, selected: &[usize]) -> std::sync::Arc<BulkSummary> {
        if let Some((cards, indexes, summary)) = &self.bulk_summary
            && cards == model.game.cards()
            && indexes == selected
        {
            return summary.clone();
        }
        let summary = std::sync::Arc::new(BulkSummary::of(selected.iter().map(|&index| &model.game.cards()[index])));
        self.bulk_summary = Some((model.game.cards().clone(), selected.to_vec(), summary.clone()));
        summary
    }

    /// The bulk form for several selected cards: only fields that needn't be unique per card.
    /// Each control shows the first card's value; changing it sets it on every selected card.
    #[allow(clippy::too_many_arguments)]
    fn draw_bulk_form(
        &mut self,
        frame: &mut Frame,
        model: &mut EditorModel,
        selected: &[usize],
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let palette = frame.palette();
        let representative = model.game.cards()[selected[0]].clone();
        let summary = self.bulk_summary(model, selected);
        let mixed = summary.mixed;
        let offset = frame.begin_scroll("cv:bulkform", x, y, width, height);
        let padding = 16.0;
        let (form_x, form_width) = (x + padding, width - 2.0 * padding);
        let half_width = (form_width - GAP) / 2.0;
        let mut row_y = y + padding - offset;
        let options = TextOptions::new().width(form_width).middle_of(28.0).color(palette.on_surface_variant);
        frame.text(&format!("{} cards selected", selected.len()), form_x, row_y, options);
        let mut delete_selected = false;
        let suggest_options = ButtonOptions::variant(ButtonVariant::Tonal).icon("auto_fix_high").id("cv:bulk:suggest");
        let suggest_width = frame.button_width("Suggest Titles...", &suggest_options);
        if frame.button(
            "Suggest Titles...",
            form_x + form_width - suggest_width,
            row_y - 6.0,
            Some(suggest_width),
            Some(40.0),
            &suggest_options,
        ) {
            let keys = selected.iter().map(|&index| model.card_keys.key(index)).collect();
            self.suggest_title = Some(SuggestTitleFlow::open(frame, None, keys));
        }
        let extra_options =
            ButtonOptions::variant(ButtonVariant::Tonal).icon("auto_fix_high").id("cv:bulk:suggestextra");
        let extra_width = frame.button_width("Suggest Extra Data...", &extra_options);
        if frame.button(
            "Suggest Extra Data...",
            form_x + form_width - suggest_width - 8.0 - extra_width,
            row_y - 6.0,
            Some(extra_width),
            Some(40.0),
            &extra_options,
        ) {
            let keys = selected.iter().map(|&index| model.card_keys.key(index)).collect();
            self.suggest_extra_data = Some(SuggestExtraDataFlow::open(frame, model, keys));
        }
        row_y += 28.0 + GAP;
        let delete_label = format!("Delete {} cards", selected.len());
        let delete_options = ButtonOptions::variant(ButtonVariant::Text).icon("delete_outline").id("cv:bulk:delete");
        let delete_width = frame.button_width(&delete_label, &delete_options);
        if frame.button(&delete_label, form_x - 12.0, row_y, Some(delete_width), Some(36.0), &delete_options) {
            delete_selected = true;
        }
        let hint = "A field marked (mixed) differs between the selected cards and shows the first card's value. \
                    Changing a field changes every selected card.";
        let hint_options = TextOptions::new()
            .width((form_width - delete_width - 4.0).max(0.0))
            .size(12.0)
            .middle_of(36.0)
            .ellipsis()
            .color(palette.on_surface_variant);
        frame.text(hint, form_x + delete_width - 4.0, row_y, hint_options);
        row_y += 36.0 + GAP;

        let apply = |model: &mut EditorModel, change: &dyn Fn(&mut CardDefinition)| {
            let cards = model.game.cards_mut();
            for &index in selected {
                change(&mut cards[index]);
            }
        };

        let has_sets = !model.game.sets.is_empty();
        let options = DropdownOptions {
            label: Some(if mixed.orientation { "Orientation (mixed)" } else { "Orientation" }),
            height: Some(44.0),
            ..DropdownOptions::default()
        };
        let orientation = frame.dropdown(
            "cv:bulk:orient",
            form_x,
            row_y,
            if has_sets { half_width } else { form_width },
            &orientation_choices(),
            representative.orientation,
            &options,
        );
        if orientation != representative.orientation {
            apply(model, &|card| card.orientation = orientation);
        }
        if has_sets {
            let options = DropdownOptions {
                label: Some(if mixed.set { "Set (mixed)" } else { "Set" }),
                height: Some(44.0),
                ..DropdownOptions::default()
            };
            let set_id = frame.dropdown(
                "cv:bulk:set",
                form_x + half_width + GAP,
                row_y,
                half_width,
                &CardViewTab::set_choices(&model.game),
                representative.set_id.clone(),
                &options,
            );
            if set_id != representative.set_id {
                apply(model, &|card| card.set_id = set_id.clone());
            }
        }
        row_y += 44.0 + GAP;

        let mut unique = representative.card_back_id.as_deref() == Some(UNIQUE_CARD_BACK_ID);
        let options = DropdownOptions {
            label: Some(if mixed.card_back { "Card Back (mixed)" } else { "Card Back" }),
            height: Some(44.0),
            ..DropdownOptions::default()
        };
        let back_id = frame.dropdown(
            "cv:bulk:back",
            form_x,
            row_y,
            if unique { half_width } else { form_width },
            &CardViewTab::back_choices(&model.game),
            representative.card_back_id.clone(),
            &options,
        );
        if back_id != representative.card_back_id {
            unique = back_id.as_deref() == Some(UNIQUE_CARD_BACK_ID);
            apply(model, &|card| card.card_back_id = back_id.clone());
        }
        if unique {
            let options = DropdownOptions {
                label: Some(if mixed.back_orientation { "Back Orientation (mixed)" } else { "Back Orientation" }),
                height: Some(44.0),
                ..DropdownOptions::default()
            };
            let back_orientation = frame.dropdown(
                "cv:bulk:backorient",
                form_x + half_width + GAP,
                row_y,
                half_width,
                &orientation_choices(),
                representative.unique_back_orientation,
                &options,
            );
            if back_orientation != representative.unique_back_orientation {
                apply(model, &|card| card.unique_back_orientation = back_orientation);
            }
        }
        row_y += 44.0;

        let is_on = |group: &str, tag: &str| summary.tag_presence(group, tag) == TagPresence::All;
        let is_partial = |group: &str, tag: &str| summary.tag_presence(group, tag) == TagPresence::Some;
        let mut toggles = Vec::new();
        let game = model.game.clone();
        row_y = self.draw_tag_sections(
            frame,
            &game,
            "cv:bulk",
            &is_on,
            &is_partial,
            &mut toggles,
            form_x,
            row_y,
            form_width,
        );
        if !toggles.is_empty() {
            apply(model, &|card| CardViewTab::apply_tag_toggles(card, &toggles));
        }

        let (unownable, toggle_height) = frame.toggle_row(
            "cv:bulk:unownable",
            if mixed.unownable { "Unownable (mixed)" } else { "Unownable" },
            Some("Always stays unowned on the table -- any player can interact with it"),
            form_x,
            row_y,
            form_width,
            representative.unownable,
            false,
        );
        if unownable != representative.unownable {
            apply(model, &|card| card.unownable = unownable);
        }
        row_y += toggle_height + padding;
        let (free, toggle_height) = frame.toggle_row(
            "cv:bulk:freecard",
            if mixed.free_card { "Free Card (mixed)" } else { "Free Card" },
            Some("On collection-mode servers, every player always has unlimited copies"),
            form_x,
            row_y,
            form_width,
            representative.is_free_card,
            false,
        );
        if free != representative.is_free_card {
            apply(model, &|card| card.is_free_card = free);
        }
        row_y += toggle_height + padding;
        if model.game.has_scenarios {
            let (scenario, toggle_height) = frame.toggle_row(
                "cv:bulk:scenariocard",
                if mixed.scenario_card { "Scenario Card (mixed)" } else { "Scenario Card" },
                Some(
                    "Belongs to a scenario's card pool (Card Placement / Deck Builder) instead of the regular player \
                     card pool",
                ),
                form_x,
                row_y,
                form_width,
                representative.is_scenario_card,
                false,
            );
            if scenario != representative.is_scenario_card {
                apply(model, &|card| card.is_scenario_card = scenario);
            }
            row_y += toggle_height + padding;
        }
        frame.end_scroll("cv:bulkform", row_y + offset - y, &ScrollbarStyle::default());
        if delete_selected {
            self.delete_selected_cards(frame, model, selected);
        }
    }

    /// Field options with this tab's Tab behaviour.
    fn field_options<'a>(&self, label: &'a str) -> TextFieldOptions<'a> {
        TextFieldOptions {
            height: Some(44.0),
            custom_tab: self.tab_navigates_inside_form,
            ..TextFieldOptions::label(label)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_form(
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
        let key = model.card_keys.key(index);
        let id = format!("cv:form:{key}");
        let selected_tab = if self.form_tab == FormTab::Extra { 1 } else { 0 };
        let picked = frame.tab_bar("cv:formtab", x, y, width, &["Main Data", "Extra Data"], selected_tab);
        self.form_tab = if picked == 1 { FormTab::Extra } else { FormTab::Main };
        let (y, height) = (y + TAB_BAR_HEIGHT, height - TAB_BAR_HEIGHT);
        if self.form_tab == FormTab::Extra {
            self.draw_extra_fields(frame, model, index, x, y, width, height);
            return;
        }

        let offset = frame.begin_scroll("cv:form:main", x, y, width, height);
        let padding = 16.0;
        let (form_x, form_width) = (x + padding, width - 2.0 * padding);
        let half_width = (form_width - GAP) / 2.0;
        let mut row_y = y + padding - offset;
        let mut tab_delta = None;
        let mut delete_requested = false;

        // Title and delete. With the title option on, Tab in the title moves to the next card.
        let mut title_options = self.field_options("Card Title");
        title_options.custom_tab |= self.tab_focuses_title;
        let mut title = model.game.cards()[index].card_title.clone();
        let response =
            frame.text_field(&format!("{id}:title"), form_x, row_y, form_width - 136.0, &mut title, &title_options);
        if title != model.game.cards()[index].card_title {
            model.game.cards_mut()[index].card_title = title;
        }
        if let Some(shift) = response.tab {
            tab_delta = Some(if shift { -1 } else { 1 });
        }
        let suggest_id = format!("{id}:suggest");
        if frame.icon_button(
            "auto_fix_high",
            form_x + form_width - 128.0,
            row_y + 2.0,
            &IconButtonOptions::tooltip("Suggest Title...").id(&suggest_id),
        ) {
            frame.ui.blur();
            self.suggest_title = Some(SuggestTitleFlow::open(frame, Some(key), Vec::new()));
        }
        let more_id = format!("{id}:more");
        if frame.icon_button(
            "more_vert",
            form_x + form_width - 84.0,
            row_y + 2.0,
            &IconButtonOptions::tooltip("Form options").id(&more_id),
        ) {
            let (mouse_x, mouse_y) = frame.ui.mouse();
            let items = vec![
                MenuItem::new("Duplicate card", FormOption::DuplicateCard).icon("content_copy"),
                MenuItem::divider(),
                MenuItem::new("Tab navigates inside form fields", FormOption::TabNavigatesInsideForm)
                    .checked(self.tab_navigates_inside_form),
                MenuItem::new("Tab focuses and selects Card Title", FormOption::TabFocusesTitle)
                    .checked(self.tab_focuses_title),
            ];
            let mut menu = ContextMenu::new("cv:optionsmenu", mouse_x - 280.0, mouse_y + 8.0, items);
            menu.width = Some(320.0);
            self.options_menu = Some(menu);
        }
        let delete_id = format!("{id}:delete");
        if frame.icon_button(
            "delete_outline",
            form_x + form_width - 40.0,
            row_y + 2.0,
            &IconButtonOptions::tooltip("Delete Card (Ctrl+Z undoes it)").id(&delete_id),
        ) {
            delete_requested = true;
        }
        row_y += 44.0 + GAP;

        let card = model.game.cards()[index].clone();
        let mut changed = card.clone();
        let has_sets = !model.game.sets.is_empty();
        let options = DropdownOptions { label: Some("Orientation"), height: Some(44.0), ..DropdownOptions::default() };
        changed.orientation = frame.dropdown(
            &format!("{id}:orient"),
            form_x,
            row_y,
            if has_sets { half_width } else { form_width },
            &orientation_choices(),
            card.orientation,
            &options,
        );
        if has_sets {
            let options = DropdownOptions { label: Some("Set"), height: Some(44.0), ..DropdownOptions::default() };
            changed.set_id = frame.dropdown(
                &format!("{id}:set"),
                form_x + half_width + GAP,
                row_y,
                half_width,
                &CardViewTab::set_choices(&model.game),
                card.set_id.clone(),
                &options,
            );
        }
        row_y += 44.0 + GAP;

        // Image: rotate buttons, file name, Choose and Clear on one line.
        let rotate_buttons_width = CardViewTab::draw_rotate_image_buttons(
            frame,
            display_card(&model.folder_path, &card).image_path,
            &format!("{id}:rotate"),
            ["Rotate Image Left", "Rotate Image Right"],
            form_x,
            row_y,
        );
        let image_x = form_x + rotate_buttons_width;
        let image_width = form_width - rotate_buttons_width;
        let choose_options = ButtonOptions::variant(ButtonVariant::Outlined);
        let choose_width = frame.button_width("Choose...", &choose_options);
        let name_width = image_width - choose_width - 4.0 - if card.image_path.is_some() { 44.0 } else { 0.0 };
        frame.outline_rect(image_x + 0.5, row_y + 0.5, name_width - 1.0, 43.0, 4.0, palette.outline, 1.0);
        let label_font = theme::font(12.0, Weight::Regular);
        let label_width = frame.fonts.width(label_font, "Image");
        let label_height = frame.fonts.height(label_font);
        frame.fill_rect(image_x + 8.0, row_y - 2.0, label_width + 8.0, 4.0, 0.0, palette.surface);
        frame.text(
            "Image",
            image_x + 12.0,
            row_y - label_height / 2.0,
            TextOptions::new().size(12.0).color(palette.on_surface_variant),
        );
        let color = if card.image_path.is_some() { palette.on_surface } else { palette.on_surface_variant };
        let options = TextOptions::new().width(name_width - 24.0).middle_of(44.0).ellipsis().color(color);
        frame.text(card.image_path.as_deref().unwrap_or("(no image)"), image_x + 12.0, row_y, options);
        let choose_id = format!("{id}:choose");
        let choose_options = ButtonOptions { id: Some(&choose_id), tooltip: Some("Choose Image..."), ..choose_options };
        if frame.button(
            "Choose...",
            image_x + name_width + 4.0,
            row_y + 2.0,
            Some(choose_width),
            Some(40.0),
            &choose_options,
        ) {
            let destination = match &card.set_id {
                None => model.folder_path.clone(),
                Some(set_id) => join_path(&[&model.folder_path, set_id]),
            };
            self.import = Some((FileImport::image(frame, destination, true), key));
        }
        if card.image_path.is_some() {
            let clear_id = format!("{id}:clear");
            if frame.icon_button(
                "close",
                image_x + image_width - 40.0,
                row_y + 2.0,
                &IconButtonOptions::tooltip("Clear Image").id(&clear_id),
            ) {
                changed.image_path = None;
            }
        }
        row_y += 44.0 + GAP;

        // Card back, plus (when Unique) rotate buttons for the unique back image in front of it and
        // its orientation beside it.
        let unique = card.card_back_id.as_deref() == Some(UNIQUE_CARD_BACK_ID);
        let back_rotate_width = if unique {
            let unique_back_path =
                resolve_card_back_image_path(&[], Some(&display_card(&model.folder_path, &card)), None).path;
            CardViewTab::draw_rotate_image_buttons(
                frame,
                unique_back_path,
                &format!("{id}:rotateback"),
                ["Rotate Unique Back Left", "Rotate Unique Back Right"],
                form_x,
                row_y,
            )
        } else {
            0.0
        };
        let options = DropdownOptions { label: Some("Card Back"), height: Some(44.0), ..DropdownOptions::default() };
        changed.card_back_id = frame.dropdown(
            &format!("{id}:back"),
            form_x + back_rotate_width,
            row_y,
            if unique { half_width - back_rotate_width } else { form_width },
            &CardViewTab::back_choices(&model.game),
            card.card_back_id.clone(),
            &options,
        );
        if unique {
            let options =
                DropdownOptions { label: Some("Back Orientation"), height: Some(44.0), ..DropdownOptions::default() };
            changed.unique_back_orientation = frame.dropdown(
                &format!("{id}:backorient"),
                form_x + half_width + GAP,
                row_y,
                half_width,
                &orientation_choices(),
                card.unique_back_orientation,
                &options,
            );
        }
        row_y += 44.0;

        let types = card.types.clone();
        let is_on = |group: &str, tag: &str| card_has_tag(&types, group, tag);
        let mut toggles = Vec::new();
        let game = model.game.clone();
        row_y =
            self.draw_tag_sections(frame, &game, &id, &is_on, &|_, _| false, &mut toggles, form_x, row_y, form_width);
        CardViewTab::apply_tag_toggles(&mut changed, &toggles);

        let (unownable, toggle_height) = frame.toggle_row(
            &format!("{id}:unownable"),
            "Unownable",
            Some("Always stays unowned on the table -- any player can interact with it"),
            form_x,
            row_y,
            form_width,
            card.unownable,
            false,
        );
        changed.unownable = unownable;
        row_y += toggle_height + padding;
        let (free, toggle_height) = frame.toggle_row(
            &format!("{id}:freecard"),
            "Free Card",
            Some("On collection-mode servers, every player always has unlimited copies"),
            form_x,
            row_y,
            form_width,
            card.is_free_card,
            false,
        );
        changed.is_free_card = free;
        row_y += toggle_height + padding;
        if model.game.has_scenarios {
            let (scenario, toggle_height) = frame.toggle_row(
                &format!("{id}:scenariocard"),
                "Scenario Card",
                Some(
                    "Belongs to a scenario's card pool (Card Placement / Deck Builder) instead of the regular player \
                     card pool",
                ),
                form_x,
                row_y,
                form_width,
                card.is_scenario_card,
                false,
            );
            changed.is_scenario_card = scenario;
            row_y += toggle_height + padding;
        }
        if model.game.uses_custom_dice {
            let dice = model.game.custom_dice.clone();
            let used = draw_card_dice(frame, &id, &mut changed.dice, &dice, form_x, row_y, form_width);
            row_y += used + padding;
        }
        if changed != card {
            model.game.cards_mut()[index] = changed;
        }
        frame.end_scroll("cv:form:main", row_y + offset - y, &ScrollbarStyle::default());
        if delete_requested {
            self.delete_card(frame, model, key);
            return;
        }
        if let Some(delta) = tab_delta {
            self.tab_to_card(frame, model, delta);
        }
    }

    /// The "Extra Data" tab: a key above a wrapping 3-line value box per extra field.
    #[allow(clippy::too_many_arguments)]
    fn draw_extra_fields(
        &mut self,
        frame: &mut Frame,
        model: &mut EditorModel,
        index: usize,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        let key = model.card_keys.key(index);
        let id = format!("cv:form:{key}");
        let offset = frame.begin_scroll("cv:form:extra", x, y, width, height);
        let padding = 16.0;
        let (form_x, form_width) = (x + padding, width - 2.0 * padding);
        let mut row_y = y + padding - offset;
        let state_id = format!("cv:extra:{key}");
        let current = model.game.cards()[index].extra_fields.clone();
        let schema = model.game.field_schema.clone();
        let schema_keys: Vec<String> = schema.iter().map(|field| field.key.clone()).collect();
        let mut extra = std::mem::take(frame.ui.state::<ExtraRows>(&state_id));
        if extra.source.as_ref() != Some(&current) || extra.schema_keys != schema_keys {
            extra.rows = current.iter().map(|(field, value)| (field.clone(), extra_value_text(value))).collect();
            extra.schema_only_keys.clear();
            for field in &schema {
                if !extra.rows.iter().any(|(key, _)| key.eq_ignore_ascii_case(&field.key)) {
                    extra.rows.push((field.key.clone(), String::new()));
                    extra.schema_only_keys.insert(field.key.clone());
                }
            }
            extra.source = Some(current);
            extra.schema_keys = schema_keys;
        }
        let value_height = frame.text_area_height(3, None);
        // Only gathered while a key is being typed: it reads every card.
        let editing_a_key = frame
            .ui
            .focus
            .as_deref()
            .is_some_and(|focus| focus.starts_with(&format!("{id}:extra")) && focus.ends_with(":k"));
        let known_field_names = if editing_a_key { extra_field_names(&model.game) } else { Vec::new() };
        let current_keys: Vec<String> = extra.rows.iter().map(|(field, _)| field.clone()).collect();
        let mut tab_delta = None;
        let mut remove = None;
        let mut changed = false;
        for row_index in 0..extra.rows.len() {
            let row_id = format!("{id}:extra{}", row_index + 1);
            let (field, value) = &mut extra.rows[row_index];
            // A declared field gets the input its kind calls for, with its label instead of an editable key.
            if let Some(declared) = schema.iter().find(|declared| declared.key.eq_ignore_ascii_case(field)) {
                let input = draw_field_input(
                    frame,
                    &format!("{row_id}:v"),
                    declared,
                    value,
                    form_x,
                    row_y,
                    form_width,
                    value_height,
                    self.tab_navigates_inside_form,
                );
                changed |= input.changed;
                if let Some(shift) = input.tab {
                    tab_delta = Some(if shift { -1 } else { 1 });
                }
                row_y += input.height + 12.0;
                continue;
            }
            let mut options = self.field_options("Key");
            options.height = Some(44.0);
            let key_field_id = format!("{row_id}:k");
            let response = frame.text_field(&key_field_id, form_x, row_y, form_width - 48.0, field, &options);
            changed |= response.changed;
            // Other cards' field names, offered while the key is being typed.
            if frame.ui.focus.as_deref() == Some(key_field_id.as_str()) {
                let typed = field.to_ascii_lowercase();
                let taken: HashSet<String> = current_keys.iter().map(|name| name.to_ascii_lowercase()).collect();
                let names: Vec<String> = known_field_names
                    .iter()
                    .filter(|name| !taken.contains(&name.to_ascii_lowercase()) || **name == *field)
                    .filter(|name| name.as_str() != field.as_str())
                    .filter(|name| typed.is_empty() || name.to_ascii_lowercase().contains(&typed))
                    .cloned()
                    .collect();
                if let Some(picked) =
                    frame.suggestion_popup(&key_field_id, &typed, &names, form_x, row_y + 44.0, form_width - 48.0)
                {
                    *field = names[picked].clone();
                    changed = true;
                    frame.ui.focus_field_at_end(&key_field_id);
                }
            }
            if let Some(shift) = response.tab {
                tab_delta = Some(if shift { -1 } else { 1 });
            }
            let remove_id = format!("{row_id}:rm");
            if frame.icon_button(
                "close",
                form_x + form_width - 40.0,
                row_y + 2.0,
                &IconButtonOptions::tooltip("Remove Field").id(&remove_id),
            ) {
                remove = Some(row_index);
            }
            row_y += 44.0 + 8.0;
            let options =
                TextFieldOptions { custom_tab: self.tab_navigates_inside_form, ..TextFieldOptions::label("Value") };
            let response =
                frame.text_area(&format!("{row_id}:v"), form_x, row_y, form_width, value_height, value, &options);
            changed |= response.changed;
            if let Some(shift) = response.tab {
                tab_delta = Some(if shift { -1 } else { 1 });
            }
            row_y += value_height + 16.0;
        }
        if let Some(row_index) = remove {
            extra.rows.remove(row_index);
            changed = true;
        }
        let add_id = format!("{id}:addfield");
        let options = ButtonOptions::variant(ButtonVariant::Text).icon("add").id(&add_id);
        if frame.button("Add Field", form_x - 8.0, row_y, None, Some(40.0), &options) {
            let taken: HashSet<&str> = extra.rows.iter().map(|(field, _)| field.as_str()).collect();
            let mut new_key = "field".to_string();
            let mut suffix = 1;
            while taken.contains(new_key.as_str()) {
                new_key = format!("field{suffix}");
                suffix += 1;
            }
            extra.rows.push((new_key, String::new()));
            changed = true;
        }
        let suggest_id = format!("{id}:suggestextra");
        let suggest_options = ButtonOptions::variant(ButtonVariant::Tonal).icon("auto_fix_high").id(&suggest_id);
        let suggest_x = form_x + 8.0 + frame.button_width("Add Field", &options);
        if frame.button("Suggest value...", suggest_x, row_y + 2.0, None, Some(36.0), &suggest_options) {
            frame.ui.blur();
            self.suggest_extra_data = Some(SuggestExtraDataFlow::open(frame, model, vec![key]));
        }
        row_y += 40.0 + 12.0;
        if changed {
            let mut object = JsonObject::new();
            for (field, value) in &extra.rows {
                if value.trim().is_empty() && extra.schema_only_keys.contains(field) {
                    continue;
                }
                let previous = extra.source.as_ref().and_then(|source| source.get(field));
                object.insert(field.clone(), typed_extra_value(value, previous));
            }
            model.game.cards_mut()[index].extra_fields = object.clone();
            extra.source = Some(object);
        }
        *frame.ui.state::<ExtraRows>(&state_id) = extra;
        frame.end_scroll("cv:form:extra", row_y + offset - y, &ScrollbarStyle::default());
        if let Some(delta) = tab_delta {
            self.tab_to_card(frame, model, delta);
        }
    }

    // -----------------------------------------------------------------------
    // Layout
    // -----------------------------------------------------------------------

    /// A draggable column divider; returns the horizontal drag this frame.
    fn split_handle(&mut self, frame: &mut Frame, id: &'static str, x: f32, y: f32, height: f32) -> f32 {
        let region = frame.ui.region(id, x, y, DIVIDER, height, RegionOptions::cursor("sizewe"));
        let color = frame.palette().outline_variant;
        frame.fill_rect(x + (DIVIDER / 2.0).floor(), y, 1.0, height, 0.0, color);
        let (mouse_x, _) = frame.ui.mouse();
        let mut delta = 0.0;
        if region.held {
            if let Some(last) = self.split_drag.get(id) {
                delta = mouse_x - last;
            }
            self.split_drag.insert(id, mouse_x);
            frame.ui.set_cursor("sizewe");
        } else {
            self.split_drag.remove(id);
        }
        delta
    }

    /// Development hook (`GAMETABLE_GAMEDEF_TAB=cards,select,extratab`): shows the Extra Data tab of the form.
    pub fn show_extra_data_tab_for_development(&mut self) {
        self.form_tab = FormTab::Extra;
    }

    /// Development hook (`GAMETABLE_GAMEDEF_TAB=cards,select,suggest`).
    pub fn open_suggest_title_for_development(&mut self) {
        self.open_suggest_title_next_frame = true;
    }

    /// Development hook (`GAMETABLE_GAMEDEF_TAB=cards,shrinkart`): opens the Shrink Card Art
    /// confirmation.
    pub fn open_shrink_card_art_for_development(&mut self, model: &EditorModel) {
        self.shrink_card_art = Some(ShrinkCardArtFlow::open(&model.folder_path, &model.game));
    }

    /// Development hook (`GAMETABLE_GAMEDEF_TAB=cards,towebp`): opens the Convert to WebP
    /// confirmation.
    pub fn open_convert_to_webp_for_development(&mut self, model: &EditorModel) {
        self.convert_to_webp = Some(ConvertToWebpFlow::open(&model.folder_path, &model.game));
    }

    /// Development hook (`GAMETABLE_GAMEDEF_TAB=cards,towebp,start`).
    pub fn start_convert_to_webp_for_development(&mut self) {
        if let Some(flow) = &mut self.convert_to_webp {
            flow.start_without_confirming_for_development();
        }
    }

    /// Development hook: starts the open Shrink Card Art flow without confirming.
    pub fn start_shrink_card_art_for_development(&mut self) {
        if let Some(flow) = &mut self.shrink_card_art {
            flow.start_without_confirming_for_development();
        }
    }

    /// A finished "Convert to WebP" for the editor to apply (it also updates the saved game).
    pub fn take_webp_conversion_to_apply(&mut self) -> Option<ConvertedCardArt> {
        self.convert_to_webp.as_mut()?.take_conversion_to_apply()
    }

    /// After the editor has applied the conversion: deletes the unused originals with a progress
    /// dialog, then shows the summary.
    pub fn finish_webp_conversion(&mut self, converted: ConvertedCardArt, applied: AppliedConversion) {
        if let Some(flow) = &mut self.convert_to_webp {
            flow.finish(converted, applied);
        }
    }

    /// Background work and its dialogs. The editor calls this on every page, so a job started
    /// here keeps going (and shows its tray) after the user moves on.
    pub fn show_flows(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        mark_file_job(frame, "cards", self.shrink_card_art.is_some() || self.convert_to_webp.is_some());
        if std::mem::take(&mut self.open_suggest_title_next_frame) {
            self.suggest_title = Some(SuggestTitleFlow::open(frame, self.selected, Vec::new()));
        }
        if let Some(flow) = &mut self.suggest_title
            && !flow.show(frame, model)
        {
            self.suggest_title = None;
        }
        if let Some(flow) = &mut self.suggest_extra_data
            && !flow.show(frame, model)
        {
            self.suggest_extra_data = None;
        }
        if let Some(flow) = &mut self.shrink_card_art
            && !flow.show(frame)
        {
            self.shrink_card_art = None;
        }
        if let Some(flow) = &mut self.convert_to_webp
            && !flow.show(frame)
        {
            self.convert_to_webp = None;
        }
    }

    fn finish_dialogs(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        self.show_flows(frame, model);
        if let Some((import, key)) = &mut self.import {
            let key = *key;
            match import.show(frame) {
                ImportResponse::Open => {}
                ImportResponse::Cancelled => self.import = None,
                ImportResponse::Imported(name) => {
                    self.import = None;
                    if let Some(index) = model.card_keys.index_of(key) {
                        model.game.cards_mut()[index].image_path = Some(name);
                    }
                }
            }
        }
        self.show_menus(frame, model);
    }

    /// The Batch tools and form options menus.
    fn show_menus(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        if let Some(menu) = &mut self.batch_menu {
            match menu.show(frame) {
                MenuResponse::Open => {}
                MenuResponse::Closed => self.batch_menu = None,
                MenuResponse::Selected(action) => {
                    self.batch_menu = None;
                    match action {
                        BatchAction::SuggestTitles => {
                            self.suggest_title = Some(SuggestTitleFlow::open(frame, self.selected, Vec::new()));
                        }
                        BatchAction::ShrinkCardArt | BatchAction::ConvertToWebp
                            if other_file_job_running(frame, "cards")
                                || self.shrink_card_art.is_some()
                                || self.convert_to_webp.is_some() =>
                        {
                            refuse_overlapping_file_job(frame);
                        }
                        BatchAction::ShrinkCardArt => {
                            self.shrink_card_art = Some(ShrinkCardArtFlow::open(&model.folder_path, &model.game));
                        }
                        BatchAction::ConvertToWebp => {
                            self.convert_to_webp = Some(ConvertToWebpFlow::open(&model.folder_path, &model.game));
                        }
                    }
                }
            }
        }
        if let Some(menu) = &mut self.options_menu {
            match menu.show(frame) {
                MenuResponse::Open => {}
                MenuResponse::Closed => self.options_menu = None,
                MenuResponse::Selected(option) => {
                    self.options_menu = None;
                    match option {
                        FormOption::DuplicateCard => {
                            if let Some(key) = self.selected {
                                self.duplicate_card(frame, model, key);
                            }
                        }
                        FormOption::TabNavigatesInsideForm => {
                            self.tab_navigates_inside_form = !self.tab_navigates_inside_form
                        }
                        FormOption::TabFocusesTitle => self.tab_focuses_title = !self.tab_focuses_title,
                    }
                }
            }
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        model.card_keys.sync(model.game.cards().len());
        self.sync_filters(&model.game);
        // Selected cards that are gone are dropped, but only when the cards have changed.
        if &self.cards_checked != model.game.cards() {
            let live: HashSet<u64> = (0..model.game.cards().len()).map(|index| model.card_keys.key(index)).collect();
            self.selected_keys.retain(|key| live.contains(key));
            if self.anchor.is_some_and(|key| !live.contains(&key)) {
                self.anchor = None;
            }
            self.cards_checked = model.game.cards().clone();
        }
        let selected = self.selected_indexes(model);
        self.selected = (selected.len() == 1).then(|| model.card_keys.key(selected[0]));
        let display_backs = display_card_backs(&model.folder_path, &model.game.card_backs);

        const ADD_CARD_BUTTON: usize = 0;
        const BATCH_TOOLS_BUTTON: usize = 1;
        let leading = [
            LeadingButton { label: "Add Card", icon: Some("add"), id: "cv:add", variant: ButtonVariant::Tonal },
            LeadingButton {
                label: "Batch tools",
                icon: Some("more_horiz"),
                id: "cv:batch",
                variant: ButtonVariant::Outlined,
            },
        ];
        let game = &model.game;
        let (filters_bottom, leading_clicked) =
            frame.card_filters("cv", &mut self.filters, game, x + 12.0, y, width - 24.0, true, &leading);
        // The search field shares its row with the card zoom control at the right.
        let search_width = width - 24.0 - CardZoom::WIDTH - 12.0;
        let mut row_y = frame.card_search(
            "cv",
            &mut self.filters,
            game,
            x + 12.0,
            filters_bottom + 12.0,
            search_width,
            Some(palette.surface),
            None,
        );
        self.card_zoom.control(frame, "cv:zoom", x + width - 12.0 - CardZoom::WIDTH, filters_bottom + 12.0);
        match leading_clicked {
            Some(ADD_CARD_BUTTON) => self.add_blank_card(model),
            Some(BATCH_TOOLS_BUTTON) => {
                let (mouse_x, mouse_y) = frame.ui.mouse();
                let items = vec![
                    MenuItem::new("Suggest Titles...", BatchAction::SuggestTitles).icon("auto_fix_high"),
                    MenuItem::divider(),
                    MenuItem::new("Shrink Card Art... (changes files)", BatchAction::ShrinkCardArt)
                        .icon("photo_size_select_large"),
                    MenuItem::new("Convert to WebP... (changes files)", BatchAction::ConvertToWebp).icon("transform"),
                ];
                let mut menu = ContextMenu::new("cv:batchmenu", mouse_x - 8.0, mouse_y + 16.0, items);
                menu.width = Some(340.0);
                self.batch_menu = Some(menu);
            }
            _ => {}
        }
        if row_y > y {
            row_y += 4.0;
        }
        let visible = self.visible(model);
        let body_height = y + height - row_y;
        self.restore_pane_widths(frame);
        let usable = width - DIVIDER * 2.0;
        let pool_width = (usable * self.pool_fraction).floor();
        let preview_width = (usable * self.preview_fraction).floor();
        let form_width = usable - pool_width - preview_width;

        frame.ui.push_clip(x, row_y, pool_width, body_height);
        self.draw_pool(frame, model, &display_backs, &visible, x, row_y, pool_width, body_height);
        frame.ui.pop_clip();
        let first_divider_x = x + pool_width;
        let delta = self.split_handle(frame, "cv:split1", first_divider_x, row_y, body_height);
        if delta != 0.0 {
            let change =
                (delta / usable).clamp(MIN_FRACTION - self.pool_fraction, self.preview_fraction - MIN_FRACTION);
            self.pool_fraction += change;
            self.preview_fraction -= change;
            self.fractions_dirty = true;
        }
        let preview_x = first_divider_x + DIVIDER;
        frame.ui.push_clip(preview_x, row_y, preview_width, body_height);
        self.draw_preview(
            frame,
            model,
            &display_backs,
            &visible,
            &selected,
            Rect::new(preview_x, row_y, preview_width, body_height),
        );
        frame.ui.pop_clip();
        let second_divider_x = preview_x + preview_width;
        let delta = self.split_handle(frame, "cv:split2", second_divider_x, row_y, body_height);
        if delta != 0.0 {
            let form_fraction = 1.0 - self.pool_fraction - self.preview_fraction;
            let change = (delta / usable).clamp(MIN_FRACTION - self.preview_fraction, form_fraction - MIN_FRACTION);
            self.preview_fraction += change;
            self.fractions_dirty = true;
        }
        self.remember_pane_widths(frame);
        let form_x = second_divider_x + DIVIDER;
        frame.ui.push_clip(form_x, row_y, form_width, body_height);
        match selected.len() {
            1 => self.draw_form(frame, model, selected[0], form_x, row_y, form_width, body_height),
            0 => {
                let options = TextOptions::new()
                    .width(form_width)
                    .middle_of(body_height)
                    .centered()
                    .color(palette.on_surface_variant);
                frame.text("Select a card to edit", form_x, row_y, options);
            }
            _ => self.draw_bulk_form(frame, model, &selected, form_x, row_y, form_width, body_height),
        }
        frame.ui.pop_clip();
        self.finish_dialogs(frame, model);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_sizes_read_as_kilobytes_then_megabytes() {
        assert_eq!(file_size_text(0), "0 KB");
        assert_eq!(file_size_text(1), "1 KB");
        assert_eq!(file_size_text(87_000), "85 KB");
        assert_eq!(file_size_text(1024 * 1024 - 1), "1024 KB");
        assert_eq!(file_size_text(1_468_006), "1.4 MB");
    }

    #[test]
    fn labels_follow_the_file_as_it_changes() {
        let folder = std::env::temp_dir().join(format!("gametable_file_info_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("card.png");
        let path_text = path.to_string_lossy().into_owned();
        crate::graphics::image_data::RgbaImage { width: 20, height: 28, pixels: vec![9; 20 * 28 * 4] }
            .save_png(&path)
            .unwrap();
        let mut cache = ImageFileInfoCache::default();
        let label = cache.label_text(Some(&path_text)).unwrap();
        assert!(label.starts_with("20 × 28 px · "), "{label}");
        std::fs::write(&path, vec![0u8; 3000]).unwrap();
        assert_eq!(cache.label_text(Some(&path_text)).as_deref(), Some("3 KB"));
        assert_eq!(cache.label_text(Some(folder.join("missing.png").to_str().unwrap())), None);
        assert_eq!(cache.label_text(None), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
