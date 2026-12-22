//! The "General" tab: the game's name and switches, its card backs (the first is the default),
//! optional table colours and its tag groups. Port of `src/ui/screens/gamedef/settings_tab.lua`
//! (`widgets/game_settings_tab.dart`). Edits apply straight to the editor's game.

use std::collections::HashMap;

use gametable_core::color::{color_from_hex, hex_from_color};
use gametable_core::models::{CardBackDefinition, GameColor, TagGroup};
use gametable_core::util::trim_lua_whitespace;
use gametable_core::uuid::new_v4_uuid;

use crate::app::Frame;
use crate::data::display_settings::{DEFAULT_CURRENT_TURN_COLOR, DEFAULT_FELT_COLOR};
use crate::data::file_system::strip_extension;
use crate::data::gamedef_ops::rename_tag_group_in_cards;
use crate::data::image_resolver::resolve_bare_image_path;
use crate::screens::gamedef::EditorModel;
use crate::screens::gamedef::common::{
    FIELD_HEIGHT, FileImport, GAP, ImportResponse, PAD, SectionAction, StableKeys, orientation_choices,
};
use crate::table::card_render::{CARD_HEIGHT, CARD_WIDTH};
use crate::ui::components::{CHIP_HEIGHT, Flow, Reorder, move_item};
use crate::ui::context::{Rect, RegionOptions};
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::master_detail::{DETAIL_HEADER_HEIGHT, FormLayout, ListRow, MasterList, RowAction, RowLeading};
use crate::ui::panel::clamp_selection;
use crate::ui::text_field::{TextFieldOptions, text_field_height};
use crate::ui::theme::{Weight, with_alpha};
use crate::ui::widgets::{BUTTON_HEIGHT, ButtonOptions, ButtonVariant, Choice, IconButtonOptions, ScrollbarStyle};

const THUMB_WIDTH: f32 = (CARD_WIDTH * 0.7) as i32 as f32;
const THUMB_HEIGHT: f32 = (CARD_HEIGHT * 0.7) as i32 as f32;
const ORIENTATION_WIDTH: f32 = 150.0;
const CHIP_GAP: f32 = 8.0;
const GAME_COLOR_FIELD_WIDTH: f32 = 220.0;
/// The colour a newly added game colour starts as.
const NEW_GAME_COLOR_HEX: &str = "#808080";

/// What a running image import is for.
enum ImportTarget {
    BackImage(u64),
    NewBack,
}

/// A tag chip being pressed or dragged.
#[derive(Debug, Default)]
struct ChipDragState {
    press: Option<(usize, f32, f32)>,
    dragging: Option<usize>,
}

/// What one card back's row reported.
struct BackRow {
    height: f32,
    delete: bool,
    make_default: bool,
}

/// One of the General pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneralSection {
    Overview,
    Colors,
    CardBacks,
    Tags,
}

impl GeneralSection {
    pub fn id(self) -> &'static str {
        match self {
            GeneralSection::Overview => "overview",
            GeneralSection::Colors => "colors",
            GeneralSection::CardBacks => "backs",
            GeneralSection::Tags => "tags",
        }
    }
}

#[derive(Default)]
pub struct SettingsTab {
    back_keys: StableKeys,
    game_color_keys: StableKeys,
    group_keys: StableKeys,
    selected_group: Option<u64>,
    new_tag: HashMap<u64, String>,
    duplicate_tag: HashMap<u64, bool>,
    import: Option<(FileImport, ImportTarget)>,
}

/// `chipWidth(tag)`.
fn chip_width(frame: &mut Frame, tag: &str) -> f32 {
    frame.text_width(tag, 14.0, Weight::Regular) + 12.0 + 28.0
}

impl SettingsTab {
    /// One card back's row: handle, thumbnail (click to choose an image), name, orientation and
    /// the Default badge or Make default button, delete.
    #[allow(clippy::too_many_arguments)]
    fn draw_card_back_row(
        &mut self,
        frame: &mut Frame,
        reorder: &Reorder,
        index: usize,
        back: &mut CardBackDefinition,
        folder: &str,
        x: f32,
        y: f32,
        width: f32,
    ) -> BackRow {
        let palette = frame.palette();
        let key = self.back_keys.key(index);
        let id = format!("gs:back:{key}");
        let fields_height = 2.0 * FIELD_HEIGHT + GAP;
        let height = (THUMB_HEIGHT + 16.0).max(fields_height + 16.0);
        reorder.handle(frame, index, x - 4.0, y + (height - 40.0) / 2.0, y, height);

        // Thumbnail: click to choose; a small clear button on hover.
        let (thumb_x, thumb_y) = (x + 40.0, y + (height - THUMB_HEIGHT) / 2.0);
        let path = back.image_path.as_deref().map(|bare| resolve_bare_image_path(folder, bare, None));
        let thumb = frame.ui.region(
            &format!("{id}:thumb"),
            thumb_x,
            thumb_y,
            THUMB_WIDTH,
            THUMB_HEIGHT,
            RegionOptions::hand().with_tooltip(Some("Choose Image...")),
        );
        frame.image_preview_box(path.as_deref(), thumb_x, thumb_y, THUMB_WIDTH, THUMB_HEIGHT);
        if thumb.hovered {
            frame.fill_rect(thumb_x, thumb_y, THUMB_WIDTH, THUMB_HEIGHT, 6.0, with_alpha(palette.on_surface, 0.08));
        }
        let mut cleared = false;
        if back.image_path.is_some() && frame.ui.hover_ignoring_layer(thumb_x, thumb_y, THUMB_WIDTH, THUMB_HEIGHT) {
            let clear_id = format!("{id}:clear");
            let options = IconButtonOptions {
                size: Some(20.0),
                id: Some(&clear_id),
                tooltip: Some("Clear Image"),
                background: Some(palette.surface),
                ..IconButtonOptions::default()
            };
            cleared = frame.icon_button("close", thumb_x + THUMB_WIDTH - 22.0, thumb_y + 2.0, &options);
        }
        if cleared {
            back.image_path = None;
        } else if thumb.clicked {
            self.import = Some((FileImport::image(frame, folder.to_string(), false), ImportTarget::BackImage(key)));
        }

        // Name on one line; orientation and the default marker on the next.
        let field_x = thumb_x + THUMB_WIDTH + 16.0;
        let right = x + width - 44.0;
        let field_y = y + (height - fields_height) / 2.0;
        frame.text_field(
            &format!("{id}:name"),
            field_x,
            field_y,
            right - field_x,
            &mut back.name,
            &TextFieldOptions::label("Name"),
        );
        let second_y = field_y + FIELD_HEIGHT + GAP;
        let options = DropdownOptions { label: Some("Orientation"), ..DropdownOptions::default() };
        back.orientation = frame.dropdown(
            &format!("{id}:orient"),
            field_x,
            second_y,
            ORIENTATION_WIDTH,
            &orientation_choices(),
            back.orientation,
            &options,
        );
        let marker_x = field_x + ORIENTATION_WIDTH + GAP;
        let mut make_default = false;
        if index == 0 {
            let badge_width = frame.text_width("Default", 12.0, Weight::Medium) + 16.0;
            let badge_y = second_y + (FIELD_HEIGHT - 24.0) / 2.0;
            frame.fill_rect(marker_x, badge_y, badge_width, 24.0, 12.0, palette.secondary_container);
            let options = TextOptions::new()
                .width(badge_width)
                .middle_of(24.0)
                .size(12.0)
                .medium()
                .centered()
                .color(palette.on_secondary_container);
            frame.text("Default", marker_x, badge_y, options);
        } else {
            let button_id = format!("{id}:makedefault");
            let options = ButtonOptions::variant(ButtonVariant::Tonal).id(&button_id);
            let button_width = frame.button_width("Make default", &options);
            make_default = frame.button(
                "Make default",
                marker_x,
                second_y + (FIELD_HEIGHT - BUTTON_HEIGHT) / 2.0,
                Some(button_width),
                None,
                &options,
            );
        }
        let delete_id = format!("{id}:del");
        let delete = frame.icon_button(
            "delete_outline",
            x + width - 40.0,
            y + (height - 40.0) / 2.0,
            &IconButtonOptions::tooltip("Remove Card Back").id(&delete_id),
        );
        BackRow { height, delete, make_default }
    }

    /// `T:drawTagChips`: a group's tags as removable chips, drag to reorder. Returns the height.
    fn draw_tag_chips(frame: &mut Frame, id: &str, tags: &mut Vec<String>, x: f32, y: f32, width: f32) -> f32 {
        let palette = frame.palette();
        let state_id = format!("{id}:chips");
        // Lay out first so drag targets know every chip's rect.
        let mut flow = Flow::new(x, y, width, CHIP_HEIGHT, CHIP_GAP);
        let rects: Vec<(f32, f32, f32)> = tags
            .iter()
            .map(|tag| {
                let chip = chip_width(frame, tag).min(width);
                let (chip_x, chip_y) = flow.place(chip);
                (chip_x, chip_y, chip)
            })
            .collect();
        let (mouse_x, mouse_y) = frame.ui.mouse();
        let dragging = frame.ui.state::<ChipDragState>(&state_id).dragging;
        let mut remove = None;
        for (index, tag) in tags.iter().enumerate() {
            let (chip_x, chip_y, chip) = rects[index];
            let body = frame.ui.region(
                &format!("{id}:chip{}", index + 1),
                chip_x,
                chip_y,
                chip - 28.0,
                CHIP_HEIGHT,
                RegionOptions::cursor("sizeall").with_tooltip(Some("Drag to reorder")),
            );
            if body.pressed && frame.ui.mouse_pressed(1) {
                frame.ui.state::<ChipDragState>(&state_id).press = Some((index, mouse_x, mouse_y));
            }
            let fill = if dragging == Some(index) {
                with_alpha(palette.primary, 0.16)
            } else {
                palette.surface_container_high
            };
            frame.fill_rect(chip_x, chip_y, chip, CHIP_HEIGHT, 8.0, fill);
            if body.hovered && dragging.is_none() {
                frame.fill_rect(chip_x, chip_y, chip, CHIP_HEIGHT, 8.0, with_alpha(palette.on_surface, 0.06));
            }
            let options = TextOptions::new().middle_of(CHIP_HEIGHT).width(chip - 12.0 - 28.0).ellipsis();
            frame.text(tag, chip_x + 12.0, chip_y, options);
            let remove_id = format!("{id}:rmtag:{}", index + 1);
            let options = IconButtonOptions::tooltip("Remove Tag").id(&remove_id).size(24.0, 24.0 * 0.6);
            if frame.icon_button("close", chip_x + chip - 28.0, chip_y + 4.0, &options) {
                remove = Some(index);
            }
        }
        // A press becomes a drag once the mouse moves a little.
        let mouse_down = frame.ui.mouse_down(1);
        let state = frame.ui.state::<ChipDragState>(&state_id);
        if let (Some((pressed, press_x, press_y)), None) = (state.press, state.dragging) {
            if !mouse_down {
                state.press = None;
            } else if (mouse_x - press_x).abs() + (mouse_y - press_y).abs() > 4.0 {
                state.dragging = Some(pressed);
            }
        }
        if let Some(from) = frame.ui.state::<ChipDragState>(&state_id).dragging {
            frame.ui.set_cursor("sizeall");
            // Insertion slot: before the nearest chip when the mouse is on its left half.
            let mut best: Option<(usize, f32)> = None;
            for (index, &(chip_x, chip_y, chip)) in rects.iter().enumerate() {
                let (center_x, center_y) = (chip_x + chip / 2.0, chip_y + CHIP_HEIGHT / 2.0);
                let distance = (mouse_x - center_x).powi(2) + ((mouse_y - center_y) * 3.0).powi(2);
                if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                    best = Some((index, distance));
                }
            }
            let slot = match best {
                Some((index, _)) => {
                    let (chip_x, _, chip) = rects[index];
                    if mouse_x < chip_x + chip / 2.0 { index } else { index + 1 }
                }
                None => 0,
            };
            if let Some(&(line_chip_x, line_y, line_chip)) = rects.get(slot.min(rects.len().saturating_sub(1))) {
                let line_x = if slot < rects.len() {
                    line_chip_x - CHIP_GAP / 2.0 - 1.0
                } else {
                    line_chip_x + line_chip + CHIP_GAP / 2.0 - 1.0
                };
                frame.fill_rect(line_x, line_y, 3.0, CHIP_HEIGHT, 1.5, palette.primary);
            }
            if !mouse_down {
                let state = frame.ui.state::<ChipDragState>(&state_id);
                state.dragging = None;
                state.press = None;
                let to = if slot > from { slot - 1 } else { slot };
                if to != from && from < tags.len() {
                    move_item(tags, from, to);
                }
            }
        }
        if let Some(index) = remove {
            tags.remove(index);
        }
        if tags.is_empty() {
            return 0.0;
        }
        flow.bottom() - y
    }

    /// The tag groups list on the left of the Tags page.
    fn draw_group_list(&mut self, frame: &mut Frame, model: &mut EditorModel, rect: Rect) {
        let rows: Vec<ListRow> = model
            .game
            .tag_groups
            .iter()
            .enumerate()
            .map(|(index, group)| {
                let count = group.tags.len();
                ListRow {
                    key: self.group_keys.key(index),
                    title: if group.name.is_empty() { "(unnamed group)".to_string() } else { group.name.clone() },
                    subtitle: format!("{count}{}", if count == 1 { " tag" } else { " tags" }),
                    leading: RowLeading::None,
                    badge: None,
                    can_duplicate: false,
                }
            })
            .collect();
        let list = MasterList {
            id: "gs:groups",
            title: "Tag Groups",
            add_label: "Add Group",
            info: Some(
                "Drag to reorder groups or the tags within them -- this also reorders their filter buttons and the \
                 tag sections on each card.",
            ),
            rows: &rows,
            selected: self.selected_group,
            reorderable: true,
            add_disabled: false,
        };
        let response = frame.master_list(&list, rect, |_, _, _, _| 0.0);
        if response.add_clicked {
            let name = unused_group_name(&model.game.tag_groups);
            model.game.tag_groups.push(TagGroup { id: new_v4_uuid(), name, tags: Vec::new() });
            self.group_keys.sync(model.game.tag_groups.len());
            self.selected_group = Some(self.group_keys.key(model.game.tag_groups.len() - 1));
        }
        if let Some(key) = response.clicked {
            self.selected_group = Some(key);
        }
        if let Some((from, to)) = response.moved {
            move_item(&mut model.game.tag_groups, from, to);
            self.group_keys.moved(from, to);
        }
        if let Some((key, RowAction::Delete)) = response.row_action
            && let Some(index) = self.group_keys.index_of(key)
        {
            self.delete_group(frame, model, index);
        }
    }

    /// Removes a group from the game. Cards keep the tags they have, so Undo restores everything.
    fn delete_group(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize) {
        let group = model.game.tag_groups.remove(index);
        self.group_keys.removed(index);
        let count = model.game.tag_groups.len();
        self.selected_group = (count > 0).then(|| self.group_keys.key(index.min(count - 1)));
        frame.ui.toast(&format!("Deleted tag group \"{}\". Undo with Ctrl+Z.", group.name), None);
    }

    /// One group's name and its tags (chips to drag into order, and a field to add more).
    fn draw_group_detail(&mut self, frame: &mut Frame, model: &mut EditorModel, index: usize, rect: Rect) {
        let key = self.group_keys.key(index);
        let id = format!("gs:group:{key}");
        let scroll_id = "gs:groupdetail";
        let offset = frame.begin_scroll(scroll_id, rect.x, rect.y, rect.width, rect.height);
        let (x, width) = (rect.x + PAD, rect.width - 2.0 * PAD);
        let mut row_y = rect.y + PAD - offset;

        let old_name = model.game.tag_groups[index].name.clone();
        let title = if old_name.is_empty() { "(unnamed group)".to_string() } else { old_name.clone() };
        let delete = frame.detail_header(&id, x, row_y, width, &title, "Delete");
        row_y += DETAIL_HEADER_HEIGHT;

        let mut layout = FormLayout::new(x, row_y, width, 420.0, 2, 16.0);
        let mut name = old_name.clone();
        let tag_count = model.game.tag_groups[index].tags.len();
        place_card(frame, &mut layout, &format!("{id}:group"), "Group", |frame, x, y, width| {
            frame.text_field(&format!("{id}:name"), x, y, width, &mut name, &TextFieldOptions::label("Group Name"));
            let palette = frame.palette();
            let count = format!("{tag_count}{}", if tag_count == 1 { " tag" } else { " tags" });
            let options = TextOptions::new().width(width).color(palette.on_surface_variant);
            frame.text(&count, x, y + FIELD_HEIGHT + GAP, options);
            FIELD_HEIGHT + GAP + 22.0
        });
        if name != old_name {
            if !old_name.is_empty() {
                rename_tag_group_in_cards(model.game.cards_mut(), &old_name, &name);
            }
            model.game.tag_groups[index].name = name;
        }

        let tags = &mut model.game.tag_groups[index].tags;
        let new_tag = &mut self.new_tag;
        let duplicate_tag = &mut self.duplicate_tag;
        place_card(frame, &mut layout, &format!("{id}:tags"), "Tags", |frame, x, y, width| {
            let mut used = 0.0;
            let chips_height = SettingsTab::draw_tag_chips(frame, &id, tags, x, y, width);
            if chips_height > 0.0 {
                used += chips_height + GAP;
            } else {
                let palette = frame.palette();
                let options = TextOptions::new().width(width).color(palette.on_surface_variant);
                frame.text("No tags yet. Type one below and press Enter.", x, y, options);
                used += 28.0;
            }
            let error = duplicate_tag.get(&key).copied().unwrap_or(false).then_some("Tag already exists");
            let field_width = 320f32.min(width - 48.0);
            let text = new_tag.entry(key).or_default();
            let options = TextFieldOptions { height: Some(40.0), error, ..TextFieldOptions::label("New tag") };
            let field = frame.text_field(&format!("{id}:newtag"), x, y + used, field_width, text, &options);
            if field.changed {
                duplicate_tag.remove(&key);
            }
            let add_id = format!("{id}:addtag");
            let add = frame.icon_button(
                "add",
                x + field_width + 4.0,
                y + used,
                &IconButtonOptions::tooltip("Add Tag").id(&add_id),
            );
            if field.submitted || add {
                let trimmed = trim_lua_whitespace(new_tag.get(&key).map_or("", String::as_str)).to_string();
                if !trimmed.is_empty() {
                    if tags.contains(&trimmed) {
                        duplicate_tag.insert(key, true);
                    } else {
                        tags.push(trimmed);
                        new_tag.insert(key, String::new());
                        duplicate_tag.remove(&key);
                    }
                }
            }
            used + text_field_height(Some(40.0), error)
        });

        row_y = layout.bottom() + PAD;
        frame.end_scroll(scroll_id, row_y + offset - rect.y, &ScrollbarStyle::default());
        if delete {
            self.delete_group(frame, model, index);
        }
    }

    /// The Tags page: groups on the left, the selected group's tags on the right.
    fn draw_tags_page(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32, height: f32) {
        let keys: Vec<u64> = (0..model.game.tag_groups.len()).map(|index| self.group_keys.key(index)).collect();
        clamp_selection(&mut self.selected_group, &keys);
        let (list_rect, detail_rect) = frame.split_panes("gs:tags", x, y, width, height, 300.0);
        frame.ui.push_clip(list_rect.x, list_rect.y, list_rect.width, list_rect.height);
        self.draw_group_list(frame, model, list_rect);
        frame.ui.pop_clip();
        frame.ui.push_clip(detail_rect.x, detail_rect.y, detail_rect.width, detail_rect.height);
        match self.selected_group.and_then(|key| self.group_keys.index_of(key)) {
            Some(index) => self.draw_group_detail(frame, model, index, detail_rect),
            None => frame.empty_detail(detail_rect, "Add a tag group to get started"),
        }
        frame.ui.pop_clip();
    }

    /// The "Game Colors" section: the game's named colours (drag to reorder, colour, name, delete)
    /// and an Add button. Every colour field in the editor can pick from them. Returns the height
    /// used.
    fn draw_game_colors(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32) -> f32 {
        let palette = frame.palette();
        let action = SectionAction { label: "Add Color", icon: Some("add"), id: "gs:addgamecolor", disabled: false };
        let (header_height, add) = frame.section_header(
            "gs:gamecolors",
            "Game Colors",
            x,
            y,
            width,
            Some(model.game.game_colors.len()),
            Some(
                "Name the colors this game uses (factions, resources, ...). Every color field in the editor has a                  Game Colors button that picks one of these.",
            ),
            Some(action),
        );
        let mut row_y = y + header_height + 4.0;
        let reorder = Reorder::begin(frame, "gs:gamecolors");
        let mut remove_color = None;
        let row_height = FIELD_HEIGHT + 8.0;
        for index in 0..model.game.game_colors.len() {
            let key = self.game_color_keys.key(index);
            let id = format!("gs:gamecolor:{key}");
            reorder.handle(frame, index, x - 4.0, row_y + (row_height - 40.0) / 2.0, row_y, row_height);
            let game_color = &mut model.game.game_colors[index];
            let field_y = row_y + 4.0;
            let color_x = x + 40.0;
            let color_width = GAME_COLOR_FIELD_WIDTH.min(width / 3.0);
            let current = color_from_hex(&game_color.color_hex).unwrap_or(0xFF80_8080);
            let (picked, _) =
                frame.color_field(&format!("{id}:color"), color_x, field_y, color_width, current, None, None);
            if picked != current {
                game_color.color_hex = format!("#{}", hex_from_color(picked));
            }
            let name_x = color_x + color_width + GAP;
            let name_width = x + width - 44.0 - name_x - GAP;
            frame.text_field(
                &format!("{id}:name"),
                name_x,
                field_y,
                name_width,
                &mut game_color.name,
                &TextFieldOptions::label("Name"),
            );
            let delete_id = format!("{id}:del");
            let delete_options = IconButtonOptions::tooltip("Delete Color").id(&delete_id);
            if frame.icon_button("delete_outline", x + width - 40.0, field_y + 4.0, &delete_options) {
                remove_color = Some(index);
            }
            row_y += row_height;
        }
        if let Some((from, to)) = reorder.finish(frame, x, width) {
            move_item(&mut model.game.game_colors, from, to);
            self.game_color_keys.moved(from, to);
        }
        if let Some(index) = remove_color {
            model.game.game_colors.remove(index);
            self.game_color_keys.removed(index);
        }
        if add {
            model.game.game_colors.push(GameColor { name: String::new(), color_hex: NEW_GAME_COLOR_HEX.to_string() });
            self.game_color_keys.sync(model.game.game_colors.len());
        }
        if model.game.game_colors.is_empty() {
            let options = TextOptions::new().middle_of(32.0).color(palette.on_surface_variant);
            frame.text("No game colors yet.", x, row_y, options);
            row_y += 32.0;
        }
        row_y - y
    }

    /// A colour field for an optional `"#RRGGBB"` game colour plus its Clear button. Returns the
    /// height used.
    #[allow(clippy::too_many_arguments)]
    fn optional_color(
        frame: &mut Frame,
        id: &str,
        label: &str,
        clear_label: &str,
        value: &mut Option<String>,
        default: u32,
        game_colors: &[GameColor],
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        let current = value.as_deref().and_then(color_from_hex).unwrap_or(default);
        let (picked, field_height) =
            frame.color_field_with_game_colors(id, x, y, width, current, Some(label), None, Some(game_colors));
        if picked != current {
            *value = Some(format!("#{}", hex_from_color(picked)));
        }
        let mut row_y = y + field_height + 4.0;
        let clear_id = format!("{id}:clear");
        let options = ButtonOptions {
            variant: ButtonVariant::Text,
            disabled: value.is_none(),
            id: Some(&clear_id),
            ..ButtonOptions::default()
        };
        let clear_width = frame.button_width(clear_label, &options);
        if frame.button(clear_label, x - 12.0, row_y, Some(clear_width), None, &options) {
            *value = None;
        }
        row_y += BUTTON_HEIGHT;
        row_y - y
    }

    fn finish_import(&mut self, frame: &mut Frame, model: &mut EditorModel) {
        let Some((import, _)) = &mut self.import else { return };
        let response = import.show(frame);
        if response == ImportResponse::Open {
            return;
        }
        let Some((_, target)) = self.import.take() else { return };
        let ImportResponse::Imported(name) = response else { return };
        match target {
            ImportTarget::BackImage(key) => {
                if let Some(index) = self.back_keys.index_of(key) {
                    model.game.card_backs[index].image_path = Some(name);
                }
            }
            ImportTarget::NewBack => model.game.card_backs.push(CardBackDefinition {
                id: new_v4_uuid(),
                name: strip_extension(&name).to_string(),
                image_path: Some(name),
                ..CardBackDefinition::default()
            }),
        }
    }

    /// Table colors: optional per-game defaults; cleared, a player's own Settings choice (or the
    /// app's default) applies. Returns the height used.
    fn draw_table_colors(
        &mut self,
        frame: &mut Frame,
        model: &mut EditorModel,
        column_x: f32,
        top: f32,
        column_width: f32,
    ) -> f32 {
        let mut row_y = top;
        let (header_height, _) = frame.section_header(
            "gs:tablecolors",
            "Table Colors",
            column_x,
            row_y,
            column_width,
            None,
            Some("Optional. Leave cleared to use the app's default, or whatever a player has picked in their own Settings."),
            None,
        );
        row_y += header_height + 4.0;
        let game = &mut model.game;
        row_y += SettingsTab::optional_color(
            frame,
            "gs:tableColor",
            "Tabletop Color",
            "Clear table color",
            &mut game.table_color,
            DEFAULT_FELT_COLOR,
            &game.game_colors,
            column_x,
            row_y,
            column_width,
        ) + GAP;
        row_y += SettingsTab::optional_color(
            frame,
            "gs:currentTurnColor",
            "Current Turn Color",
            "Clear current turn color",
            &mut game.current_turn_color,
            DEFAULT_CURRENT_TURN_COLOR,
            &game.game_colors,
            column_x,
            row_y,
            column_width,
        );
        row_y - top
    }

    /// A switch with its explanation under it (not hidden in a tooltip). Returns the height used.
    #[allow(clippy::too_many_arguments)]
    fn feature_switch(
        frame: &mut Frame,
        id: &str,
        label: &str,
        description: &str,
        value: &mut bool,
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        let palette = frame.palette();
        let (switched, toggle_height) = frame.toggle_row(id, label, None, x, y, width, *value, false);
        *value = switched;
        let options = TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant);
        frame.text(description, x, y + toggle_height, options);
        toggle_height + frame.text_height(description, width, 12.0, Weight::Regular) + GAP
    }

    /// Overview: the name, how the table is shown, and the switches for the optional pages.
    fn draw_overview(&mut self, frame: &mut Frame, model: &mut EditorModel, layout: &mut FormLayout) {
        let game = &mut model.game;
        place_card(frame, layout, "gs:game", "Game", |frame, x, y, width| {
            frame.text_field("gs:name", x, y, width, &mut game.name, &TextFieldOptions::label("Game Name"));
            let used = FIELD_HEIGHT + GAP;
            used + SettingsTab::feature_switch(
                frame,
                "gs:sameorient",
                "Same Table Orientation For Everyone",
                "Cooperative games: the shared table and any cards placed on it look the same for every player, \
                 regardless of seat, instead of appearing mirrored for players sitting across the table.",
                &mut game.same_orientation_for_all,
                x,
                y + used,
                width,
            )
        });
        place_card(frame, layout, "gs:pages", "Optional pages", |frame, x, y, width| {
            let mut used = 0.0;
            used += SettingsTab::feature_switch(
                frame,
                "gs:scenarios",
                "Contains Scenarios",
                "Named setups (shared zones, starting cards, cards placed on the table) the host can load from the \
                 Game Menu. Adds the Scenarios page.",
                &mut game.has_scenarios,
                x,
                y + used,
                width,
            );
            used += SettingsTab::feature_switch(
                frame,
                "gs:usestokens",
                "Uses Tokens",
                "Named, reusable images (investigator or resource tokens) placed on the table or drawn from a Token \
                 Bag. Adds the Tokens page.",
                &mut game.uses_tokens,
                x,
                y + used,
                width,
            );
            used += SettingsTab::feature_switch(
                frame,
                "gs:usescustomdice",
                "Uses Custom Dice",
                "Dice that show amounts of your own glyphs (swords, coins, shields...) on their faces, as in Star \
                 Wars Destiny or Dice Masters. Adds the Custom Dice page.",
                &mut game.uses_custom_dice,
                x,
                y + used,
                width,
            );
            used
        });
    }

    /// Colors: the game's named colours, and the optional table colours.
    fn draw_colors(&mut self, frame: &mut Frame, model: &mut EditorModel, layout: &mut FormLayout) {
        place_card(frame, layout, "gs:gamecolorscard", "", |frame, x, y, width| {
            self.draw_game_colors(frame, model, x, y, width)
        });
        place_card(frame, layout, "gs:tablecolorscard", "", |frame, x, y, width| {
            self.draw_table_colors(frame, model, x, y, width)
        });
    }

    /// Card Backs: the list (the first is the default) and the back for scenario cards.
    fn draw_card_backs(&mut self, frame: &mut Frame, model: &mut EditorModel, layout: &mut FormLayout) {
        place_card(frame, layout, "gs:backscard", "", |frame, x, y, width| {
            self.draw_card_back_list(frame, model, x, y, width)
        });
        if model.game.cards().iter().any(|card| card.is_scenario_card) {
            let palette = frame.palette();
            place_card(frame, layout, "gs:scenariobackcard", "Scenario cards", |frame, x, y, width| {
                let mut choices = vec![Choice::new(None, "(Use Default)")];
                choices.extend(
                    model.game.card_backs.iter().map(|back| Choice::new(Some(back.id.clone()), back.name.clone())),
                );
                let options = DropdownOptions { label: Some("Scenario Card Back"), ..DropdownOptions::default() };
                model.game.scenario_card_back_id = frame.dropdown(
                    "gs:scenarioback",
                    x,
                    y,
                    width,
                    &choices,
                    model.game.scenario_card_back_id.clone(),
                    &options,
                );
                let note =
                    "The back shown for cards marked \"Scenario Card\" on the Cards page, unless a card picks its own.";
                let options = TextOptions::new().width(width).size(12.0).color(palette.on_surface_variant);
                frame.text(note, x, y + FIELD_HEIGHT + 4.0, options);
                FIELD_HEIGHT + 4.0 + frame.text_height(note, width, 12.0, Weight::Regular)
            });
        }
    }

    /// The card backs, with an Add button. Returns the height used.
    fn draw_card_back_list(&mut self, frame: &mut Frame, model: &mut EditorModel, x: f32, y: f32, width: f32) -> f32 {
        let palette = frame.palette();
        let action = SectionAction { label: "Add Card Back...", icon: Some("add"), id: "gs:addback", disabled: false };
        let (header_height, add) = frame.section_header(
            "gs:backs",
            "Card Backs",
            x,
            y,
            width,
            Some(model.game.card_backs.len()),
            Some(
                "The first one is this game's default -- drag to reorder, or use Make default. Each card can then \
                 pick a specific back (or \"Unique\") on the Cards page.",
            ),
            Some(action),
        );
        if add {
            self.import = Some((FileImport::image(frame, model.folder_path.clone(), false), ImportTarget::NewBack));
        }
        let mut row_y = y + header_height + 4.0;
        let reorder = Reorder::begin(frame, "gs:backs");
        let mut remove_back = None;
        let mut make_default = None;
        let folder = model.folder_path.clone();
        for index in 0..model.game.card_backs.len() {
            if index > 0 {
                frame.divider(x + 40.0, row_y, width - 40.0, None);
            }
            let mut back = model.game.card_backs[index].clone();
            let row = self.draw_card_back_row(frame, &reorder, index, &mut back, &folder, x, row_y, width);
            model.game.card_backs[index] = back;
            if row.delete {
                remove_back = Some(index);
            }
            if row.make_default {
                make_default = Some(index);
            }
            row_y += row.height;
        }
        if let Some((from, to)) = reorder.finish(frame, x, width) {
            move_item(&mut model.game.card_backs, from, to);
            self.back_keys.moved(from, to);
        }
        if let Some(index) = make_default {
            move_item(&mut model.game.card_backs, index, 0);
            self.back_keys.moved(index, 0);
        }
        if let Some(index) = remove_back {
            model.game.card_backs.remove(index);
            self.back_keys.removed(index);
        }
        if model.game.card_backs.is_empty() {
            let options = TextOptions::new().middle_of(32.0).color(palette.on_surface_variant);
            frame.text("No card backs yet.", x, row_y, options);
            row_y += 32.0;
        }
        row_y - y
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        model: &mut EditorModel,
        section: GeneralSection,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) {
        self.back_keys.sync(model.game.card_backs.len());
        self.game_color_keys.sync(model.game.game_colors.len());
        self.group_keys.sync(model.game.tag_groups.len());
        if section == GeneralSection::Tags {
            self.draw_tags_page(frame, model, x, y, width, height);
            return;
        }
        let scroll_id = format!("gs:scroll:{}", section.id());
        let offset = frame.begin_scroll(&scroll_id, x, y, width, height);
        let mut layout = FormLayout::new(x + PAD, y + PAD - offset, width - 2.0 * PAD, 440.0, 2, 16.0);
        match section {
            GeneralSection::Overview => self.draw_overview(frame, model, &mut layout),
            GeneralSection::Colors => self.draw_colors(frame, model, &mut layout),
            GeneralSection::CardBacks => self.draw_card_backs(frame, model, &mut layout),
            GeneralSection::Tags => {}
        }
        frame.end_scroll(&scroll_id, layout.bottom() + PAD + offset - y, &ScrollbarStyle::default());
        self.finish_import(frame, model);
    }
}

/// Lays one titled form card into the layout. An empty title draws the card without one.
fn place_card(
    frame: &mut Frame,
    layout: &mut FormLayout,
    id: &str,
    title: &str,
    content: impl FnOnce(&mut Frame, f32, f32, f32) -> f32,
) {
    let (card_x, card_y, card_width) = layout.next_card();
    let title = (!title.is_empty()).then_some(title);
    let height = frame.form_card(id, card_x, card_y, card_width, title, content);
    layout.finish_card(height);
}

/// "New group", or "New group 2" and so on when that name is taken.
fn unused_group_name(groups: &[TagGroup]) -> String {
    let taken = |name: &str| groups.iter().any(|group| group.name == name);
    let mut name = "New group".to_string();
    let mut number = 2;
    while taken(&name) {
        name = format!("New group {number}");
        number += 1;
    }
    name
}
