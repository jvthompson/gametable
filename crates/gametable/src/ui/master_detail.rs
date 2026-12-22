//! The list and detail layout shared by the game definition editor's pages: a searchable,
//! reorderable list with an Add button and a row menu on the left, a draggable divider, and the
//! selected item's form on the right made of cards that fill the width.

use crate::app::Frame;
use crate::screens::gamedef::common::SectionAction;
use crate::ui::components::Reorder;
use crate::ui::context::{Rect, RegionOptions};
use crate::ui::draw::TextOptions;
use crate::ui::overlays::{ContextMenu, MenuItem, MenuResponse};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::with_alpha;
use crate::ui::widgets::{IconButtonOptions, ScrollbarStyle};

const ROW_HEIGHT: f32 = 56.0;
const ROW_GAP: f32 = 2.0;
const DIVIDER_WIDTH: f32 = 5.0;
const MINIMUM_LIST_WIDTH: f32 = 220.0;
/// The most of the width the list may take.
const MAXIMUM_LIST_FRACTION: f32 = 0.5;
/// Lists with more rows than this get a search box.
const SEARCH_FROM_ROWS: usize = 6;
/// A form card never gets wider than this; fields stretched across a wide window are hard to read.
const MAXIMUM_CARD_WIDTH: f32 = 640.0;

/// What a row shows at its left, after the drag handle.
#[derive(Debug, Clone)]
pub enum RowLeading {
    None,
    Icon(&'static str),
    /// A thumbnail: the image path, or `None` for the empty-image icon.
    Image(Option<String>),
}

/// One row of a [`Frame::master_list`].
#[derive(Debug, Clone)]
pub struct ListRow {
    /// Follows the item through reorders, adds and removes.
    pub key: u64,
    pub title: String,
    pub subtitle: String,
    pub leading: RowLeading,
    /// Small text at the right (for example "on table").
    pub badge: Option<String>,
    pub can_duplicate: bool,
}

/// What a row's menu offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Duplicate,
    Delete,
}

/// What the list's owner provides.
pub struct MasterList<'a> {
    pub id: &'a str,
    pub title: &'a str,
    /// The Add button's label, such as "Add".
    pub add_label: &'a str,
    pub info: Option<&'a str>,
    pub rows: &'a [ListRow],
    pub selected: Option<u64>,
    /// Reordering is off for lists whose order doesn't matter.
    pub reorderable: bool,
    /// The Add button is greyed (something is running).
    pub add_disabled: bool,
}

/// What happened in the list this frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MasterListResponse {
    pub add_clicked: bool,
    pub clicked: Option<u64>,
    /// `(from, to)` for `move_item`; never while the search box has text.
    pub moved: Option<(usize, usize)>,
    pub row_action: Option<(u64, RowAction)>,
}

#[derive(Default)]
struct SearchText(String);

/// Which list the arrow keys move through: the one a row was last clicked in.
#[derive(Default)]
struct ActiveList(String);

#[derive(Default)]
struct RowMenu(Option<(u64, ContextMenu<RowAction>)>);

/// The list pane's width this session, and whether the divider was being dragged last frame.
#[derive(Default)]
struct ListWidth {
    width: Option<f32>,
    was_dragging: bool,
}

#[derive(Default)]
struct CardHeight(f32);

/// Whether a row passes the search text (case-insensitive, title or subtitle).
fn matches_search(row: &ListRow, search: &str) -> bool {
    let search = search.trim().to_lowercase();
    search.is_empty() || row.title.to_lowercase().contains(&search) || row.subtitle.to_lowercase().contains(&search)
}

/// Places form cards in as many columns as fit, each card under the shortest column.
#[derive(Debug, Clone)]
pub struct FormLayout {
    x: f32,
    top: f32,
    column_width: f32,
    gap: f32,
    column_bottoms: Vec<f32>,
    next_column: usize,
}

impl FormLayout {
    /// `minimum_column_width` is the narrowest a card may get before the columns drop to fewer, and
    /// `maximum_columns` keeps a form with few cards from being spread thin on a wide window.
    pub fn new(
        x: f32,
        top: f32,
        width: f32,
        minimum_column_width: f32,
        maximum_columns: usize,
        gap: f32,
    ) -> FormLayout {
        let fitting = (((width + gap) / (minimum_column_width + gap)).floor() as usize).max(1);
        let count = fitting.min(maximum_columns.max(1));
        let column_width = ((width - gap * (count - 1) as f32) / count as f32).floor().min(MAXIMUM_CARD_WIDTH);
        FormLayout { x, top, column_width, gap, column_bottoms: vec![top; count], next_column: 0 }
    }

    /// Where the next card goes: `(x, y, width)`. Call [`FormLayout::finish_card`] with its height.
    pub fn next_card(&mut self) -> (f32, f32, f32) {
        let column = self
            .column_bottoms
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(index, _)| index)
            .unwrap_or(0);
        self.next_column = column;
        (self.x + column as f32 * (self.column_width + self.gap), self.column_bottoms[column], self.column_width)
    }

    pub fn finish_card(&mut self, height: f32) {
        self.column_bottoms[self.next_column] += height + self.gap;
    }

    /// The y below every card.
    pub fn bottom(&self) -> f32 {
        self.column_bottoms.iter().copied().fold(self.top, f32::max)
    }

    pub fn columns(&self) -> usize {
        self.column_bottoms.len()
    }
}

impl Frame<'_> {
    /// Splits `(x, y, width, height)` into a list pane and a detail pane with a draggable divider,
    /// and returns their rectangles `(list, detail)`. The list width is remembered for the
    /// session. The caller clips and draws each pane.
    pub fn split_panes(
        &mut self,
        id: &str,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        default_list_width: f32,
    ) -> (Rect, Rect) {
        let palette = self.palette();
        let maximum = (width * MAXIMUM_LIST_FRACTION).floor().max(MINIMUM_LIST_WIDTH);
        let width_id = format!("{id}:width");
        // The width the user last chose is kept in the app settings, so it survives restarts.
        let setting_key = format!("ui_split:{id}");
        let remembered = self.settings.number(&setting_key).map(|width| width as f32);
        let mut list_width = self
            .ui
            .state::<ListWidth>(&width_id)
            .width
            .or(remembered)
            .unwrap_or(default_list_width)
            .clamp(MINIMUM_LIST_WIDTH, maximum);
        let region = self.ui.region(
            &format!("{id}:divider"),
            x + list_width,
            y,
            DIVIDER_WIDTH,
            height,
            RegionOptions::cursor("sizewe"),
        );
        if region.held {
            let (mouse_x, _) = self.ui.mouse();
            list_width = (mouse_x - x - DIVIDER_WIDTH / 2.0).clamp(MINIMUM_LIST_WIDTH, maximum).floor();
            let state = self.ui.state::<ListWidth>(&width_id);
            state.width = Some(list_width);
            state.was_dragging = true;
        } else if std::mem::take(&mut self.ui.state::<ListWidth>(&width_id).was_dragging) {
            self.settings.set(&setting_key, f64::from(list_width));
        }
        let divider_color = if region.hovered || region.held { palette.primary } else { palette.outline_variant };
        self.fill_rect(x + list_width + (DIVIDER_WIDTH - 1.0) / 2.0, y, 1.0, height, 0.0, divider_color);
        let list = Rect::new(x, y, list_width, height);
        let detail = Rect::new(x + list_width + DIVIDER_WIDTH, y, width - list_width - DIVIDER_WIDTH, height);
        (list, detail)
    }

    /// The message shown in a detail pane with nothing selected.
    pub fn empty_detail(&mut self, rect: Rect, message: &str) {
        let color = self.palette().on_surface_variant;
        let options = TextOptions::new().width(rect.width).middle_of(rect.height).centered().color(color);
        self.text(message, rect.x, rect.y, options);
    }

    /// Up and Down move the selection through the rows shown, in the list a row was last clicked in
    /// (never while a text field has the keys or a dialog is open).
    fn move_selection_with_arrow_keys(&mut self, list: &MasterList, search: &str, response: &mut MasterListResponse) {
        const ACTIVE_LIST: &str = "md:activelist";
        if response.clicked.is_some() {
            self.ui.state::<ActiveList>(ACTIVE_LIST).0 = list.id.to_string();
        }
        if self.ui.state::<ActiveList>(ACTIVE_LIST).0 != list.id
            || self.ui.focus.is_some()
            || self.ui.any_overlay_open()
        {
            return;
        }
        let steps: Vec<isize> = self
            .ui
            .input
            .keys
            .iter()
            .filter_map(|press| match press.key {
                "down" => Some(1),
                "up" => Some(-1),
                _ => None,
            })
            .collect();
        if steps.is_empty() {
            return;
        }
        let shown: Vec<u64> = list.rows.iter().filter(|row| matches_search(row, search)).map(|row| row.key).collect();
        let mut position = list.selected.and_then(|key| shown.iter().position(|&known| known == key));
        for step in steps {
            position = match position {
                None => Some(if step > 0 { 0 } else { shown.len().saturating_sub(1) }),
                Some(current) => Some(current.saturating_add_signed(step).min(shown.len().saturating_sub(1))),
            };
        }
        if let Some(key) = position.and_then(|position| shown.get(position)).copied()
            && list.selected != Some(key)
        {
            response.clicked = Some(key);
        }
    }

    /// The list pane: header with an Add button, an optional search box, and the rows.
    /// `below_header` draws anything extra under the header (it returns the height it used).
    pub fn master_list(
        &mut self,
        list: &MasterList,
        rect: Rect,
        below_header: impl FnOnce(&mut Frame, f32, f32, f32) -> f32,
    ) -> MasterListResponse {
        let palette = self.palette();
        let mut response = MasterListResponse::default();
        self.fill_rect(rect.x, rect.y, rect.width, rect.height, 0.0, palette.surface_container);

        let action = SectionAction {
            label: list.add_label,
            icon: Some("add"),
            id: &format!("{}:add", list.id),
            disabled: list.add_disabled,
        };
        let (header_height, add_clicked) = self.section_header(
            &format!("{}:header", list.id),
            list.title,
            rect.x + 16.0,
            rect.y + 8.0,
            rect.width - 32.0,
            Some(list.rows.len()),
            list.info,
            Some(action),
        );
        response.add_clicked = add_clicked;
        let mut top = rect.y + 8.0 + header_height + 4.0;
        top += below_header(self, rect.x + 16.0, top, rect.width - 32.0);

        let search_id = format!("{}:search", list.id);
        let show_search = list.rows.len() > SEARCH_FROM_ROWS;
        let mut search = std::mem::take(&mut self.ui.state::<SearchText>(&search_id).0);
        if show_search {
            let options = TextFieldOptions { height: Some(40.0), ..TextFieldOptions::label("Search") };
            self.text_field(&search_id, rect.x + 12.0, top, rect.width - 24.0, &mut search, &options);
            top += 40.0 + 8.0;
        } else {
            search.clear();
        }
        let searching = !search.trim().is_empty();

        let scroll_id = format!("{}:scroll", list.id);
        let list_height = rect.y + rect.height - top;
        let offset = self.begin_scroll(&scroll_id, rect.x, top, rect.width, list_height);
        let reorder = Reorder::begin(self, &format!("{}:reorder", list.id));
        let mut row_y = top - offset;
        let mut shown = 0;
        for (index, row) in list.rows.iter().enumerate() {
            if !matches_search(row, &search) {
                continue;
            }
            shown += 1;
            // A row scrolled out of view is only recorded (for the drop line), not drawn.
            if row_y + ROW_HEIGHT < top || row_y > top + list_height {
                reorder.record_row(self, index, row_y, ROW_HEIGHT);
                row_y += ROW_HEIGHT + ROW_GAP;
                continue;
            }
            let selected = list.selected == Some(row.key);
            self.draw_list_row(
                list,
                row,
                index,
                selected,
                searching,
                &reorder,
                rect.x + 8.0,
                row_y,
                rect.width - 16.0,
                &mut response,
            );
            row_y += ROW_HEIGHT + ROW_GAP;
        }
        if shown == 0 && !list.rows.is_empty() {
            let options = TextOptions::new().color(palette.on_surface_variant);
            self.text("Nothing matches the search.", rect.x + 16.0, row_y + 8.0, options);
        }
        if let Some(moved) = reorder.finish(self, rect.x + 8.0, rect.width - 16.0) {
            response.moved = Some(moved);
        }
        self.end_scroll(&scroll_id, shown as f32 * (ROW_HEIGHT + ROW_GAP) + 12.0, &ScrollbarStyle::default());
        self.move_selection_with_arrow_keys(list, &search, &mut response);
        self.ui.state::<SearchText>(&search_id).0 = search;
        self.show_row_menu(&format!("{}:menu", list.id), &mut response);
        response
    }

    /// One row; fills `response` with what the user did to it.
    #[allow(clippy::too_many_arguments)]
    fn draw_list_row(
        &mut self,
        list: &MasterList,
        row: &ListRow,
        index: usize,
        selected: bool,
        searching: bool,
        reorder: &Reorder,
        x: f32,
        y: f32,
        width: f32,
        response: &mut MasterListResponse,
    ) {
        let palette = self.palette();
        let has_handle = list.reorderable && !searching;
        let content_x = x + if has_handle { 40.0 } else { 8.0 };
        let menu_width = 36.0;
        let region = self.ui.region(
            &format!("{}:row:{}", list.id, row.key),
            content_x,
            y,
            x + width - menu_width - content_x,
            ROW_HEIGHT,
            RegionOptions::hand(),
        );
        if selected {
            self.fill_rect(x, y, width, ROW_HEIGHT, 8.0, palette.secondary_container);
        } else if region.hovered {
            self.fill_rect(x, y, width, ROW_HEIGHT, 8.0, with_alpha(palette.on_surface, 0.05));
        }
        if has_handle {
            reorder.handle(self, index, x, y + (ROW_HEIGHT - 40.0) / 2.0, y, ROW_HEIGHT);
        }
        let mut text_x = content_x;
        let foreground = if selected { palette.on_secondary_container } else { palette.on_surface };
        match &row.leading {
            RowLeading::None => {}
            RowLeading::Icon(icon) => {
                self.icon_centered(icon, text_x, y, 28.0, ROW_HEIGHT, 22.0, palette.on_surface_variant);
                text_x += 36.0;
            }
            RowLeading::Image(path) => {
                self.image_preview_box(path.as_deref(), text_x, y + (ROW_HEIGHT - 40.0) / 2.0, 40.0, 40.0);
                text_x += 52.0;
            }
        }
        let badge_width = row
            .badge
            .as_ref()
            .map_or(0.0, |badge| self.text_width(badge, 12.0, crate::ui::theme::Weight::Medium) + 8.0);
        let text_right = x + width - menu_width - badge_width;
        let title = if row.title.is_empty() { "(unnamed)" } else { row.title.as_str() };
        let mut title_options = TextOptions::new().width(text_right - text_x).ellipsis().color(foreground);
        if selected {
            title_options = title_options.medium();
        }
        self.text(title, text_x, y + 9.0, title_options);
        let subtitle_options =
            TextOptions::new().width(text_right - text_x).ellipsis().size(12.0).color(palette.on_surface_variant);
        self.text(&row.subtitle, text_x, y + 30.0, subtitle_options);
        if let Some(badge) = &row.badge {
            let options =
                TextOptions::new().size(12.0).medium().middle_of(ROW_HEIGHT).color(palette.on_surface_variant);
            self.text(badge, text_right + 4.0, y, options);
        }
        let menu_id = format!("{}:rowmenu:{}", list.id, row.key);
        let menu_options = IconButtonOptions::tooltip("More").id(&menu_id).size(32.0, 20.0);
        if (region.hovered || selected)
            && self.icon_button("more_vert", x + width - menu_width, y + (ROW_HEIGHT - 32.0) / 2.0, &menu_options)
        {
            let (mouse_x, mouse_y) = self.ui.mouse();
            let mut items = Vec::new();
            if row.can_duplicate {
                items.push(MenuItem::new("Duplicate", RowAction::Duplicate).icon("content_copy"));
            }
            items.push(MenuItem::new("Delete", RowAction::Delete).icon("delete_outline"));
            let menu = ContextMenu::new(format!("{}:menu", list.id), mouse_x - 160.0, mouse_y + 8.0, items);
            self.ui.state::<RowMenu>(&format!("{}:menu", list.id)).0 = Some((row.key, menu));
        }
        if region.clicked {
            response.clicked = Some(row.key);
            self.ui.blur();
        }
    }

    fn show_row_menu(&mut self, id: &str, response: &mut MasterListResponse) {
        let Some((key, mut menu)) = self.ui.state::<RowMenu>(id).0.take() else { return };
        match menu.show(self) {
            MenuResponse::Open => self.ui.state::<RowMenu>(id).0 = Some((key, menu)),
            MenuResponse::Closed => {}
            MenuResponse::Selected(action) => response.row_action = Some((key, action)),
        }
    }

    /// A detail pane's title row with a delete action on the right. Returns whether Delete was
    /// clicked; the height used is [`DETAIL_HEADER_HEIGHT`].
    pub fn detail_header(&mut self, id: &str, x: f32, y: f32, width: f32, title: &str, delete_label: &str) -> bool {
        use crate::ui::widgets::{ButtonOptions, ButtonVariant};
        let delete_id = format!("{id}:delete");
        let options = ButtonOptions::variant(ButtonVariant::Text).icon("delete_outline").id(&delete_id);
        let delete_width = self.button_width(delete_label, &options);
        let title_options =
            TextOptions::new().size(20.0).medium().middle_of(40.0).width(width - delete_width - 12.0).ellipsis();
        self.text(title, x, y, title_options);
        self.button(delete_label, x + width - delete_width, y, Some(delete_width), Some(40.0), &options)
    }

    /// A titled card whose height is the content's: it is drawn at the height the content had on
    /// the previous frame, so a card appears one frame late at most. `content` draws inside the
    /// card at `(x, y, width)` and returns the height it used. Returns the card's total height.
    #[allow(clippy::too_many_arguments)]
    pub fn form_card(
        &mut self,
        id: &str,
        x: f32,
        y: f32,
        width: f32,
        title: Option<&str>,
        content: impl FnOnce(&mut Frame, f32, f32, f32) -> f32,
    ) -> f32 {
        let palette = self.palette();
        let padding = 16.0;
        let height_id = format!("{id}:height");
        let previous = self.ui.state::<CardHeight>(&height_id).0;
        self.card(x, y, width, previous, Some(12.0), Some(palette.surface), true);
        let mut inner_y = y + padding;
        if let Some(title) = title {
            let options = TextOptions::new().size(12.0).bold().color(palette.on_surface_variant).middle_of(20.0);
            self.text(&title.to_uppercase(), x + padding, inner_y, options);
            inner_y += 28.0;
        }
        let used = content(self, x + padding, inner_y, width - 2.0 * padding);
        let height = (inner_y - y) + used + padding;
        self.ui.state::<CardHeight>(&height_id).0 = height;
        height
    }
}

/// Lays one titled form card into the layout, under the shortest column. An empty title draws the
/// card without one.
pub fn place_form_card(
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

/// Height of [`Frame::detail_header`] plus the gap under it.
pub const DETAIL_HEADER_HEIGHT: f32 = 56.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn row(title: &str, subtitle: &str) -> ListRow {
        ListRow {
            key: 1,
            title: title.into(),
            subtitle: subtitle.into(),
            leading: RowLeading::None,
            badge: None,
            can_duplicate: false,
        }
    }

    #[test]
    fn search_matches_title_or_subtitle_ignoring_case() {
        let row = row("Health Counter", "Counter");
        assert!(matches_search(&row, ""));
        assert!(matches_search(&row, "  health "));
        assert!(matches_search(&row, "COUNTER"));
        assert!(!matches_search(&row, "deck"));
    }

    #[test]
    fn form_layout_uses_as_many_columns_as_fit() {
        assert_eq!(FormLayout::new(0.0, 0.0, 900.0, 420.0, 4, 16.0).columns(), 2);
        assert_eq!(FormLayout::new(0.0, 0.0, 600.0, 420.0, 4, 16.0).columns(), 1);
        assert_eq!(FormLayout::new(0.0, 0.0, 1400.0, 420.0, 4, 16.0).columns(), 3);
        assert_eq!(FormLayout::new(0.0, 0.0, 3000.0, 420.0, 2, 16.0).columns(), 2, "capped");
    }

    #[test]
    fn cards_go_under_the_shortest_column() {
        let mut layout = FormLayout::new(10.0, 100.0, 900.0, 420.0, 4, 16.0);
        let (first_x, first_y, width) = layout.next_card();
        assert_eq!((first_x, first_y, width), (10.0, 100.0, 442.0));
        layout.finish_card(200.0);
        let (second_x, second_y, _) = layout.next_card();
        assert_eq!((second_x, second_y), (10.0 + 442.0 + 16.0, 100.0));
        layout.finish_card(50.0);
        // The right column is shorter now, so the third card goes there.
        let (third_x, third_y, _) = layout.next_card();
        assert_eq!((third_x, third_y), (10.0 + 442.0 + 16.0, 166.0));
        layout.finish_card(10.0);
        assert_eq!(layout.bottom(), 316.0);
    }
}
