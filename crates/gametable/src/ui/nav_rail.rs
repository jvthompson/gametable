//! A vertical navigation rail: grouped, labelled entries that collapse to icons only.
//! Used by the game definition editor to choose a page.

use crate::app::Frame;
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::theme::{Weight, with_alpha};
use crate::ui::widgets::ScrollbarStyle;

/// Width with labels showing.
pub const RAIL_EXPANDED_WIDTH: f32 = 216.0;
/// Width showing icons only.
pub const RAIL_COLLAPSED_WIDTH: f32 = 60.0;

const ENTRY_HEIGHT: f32 = 36.0;
const GROUP_TITLE_HEIGHT: f32 = 26.0;
const GROUP_GAP: f32 = 6.0;
const TOGGLE_HEIGHT: f32 = 40.0;
const ENTRY_INSET: f32 = 8.0;

/// What a rail entry shows at its right end.
#[derive(Debug, Clone, PartialEq)]
pub enum RailBadge {
    /// How many items the page holds.
    Count(usize),
    /// A short word, such as "Off".
    Text(&'static str),
    /// Problems found on the page; drawn in the warning colour.
    Problems(usize),
}

#[derive(Debug, Clone)]
pub struct RailEntry<'a> {
    pub id: &'a str,
    pub icon: &'a str,
    pub label: &'a str,
    pub badge: Option<RailBadge>,
    /// Drawn faded, for a page whose feature is switched off.
    pub dimmed: bool,
}

#[derive(Debug, Clone)]
pub struct RailGroup<'a> {
    pub title: &'a str,
    pub entries: Vec<RailEntry<'a>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RailResponse {
    /// The id of the entry clicked this frame.
    pub clicked: Option<String>,
    /// The collapse/expand button was clicked.
    pub toggled: bool,
}

/// The rail's width for the collapsed state.
pub fn rail_width(collapsed: bool) -> f32 {
    if collapsed { RAIL_COLLAPSED_WIDTH } else { RAIL_EXPANDED_WIDTH }
}

/// The height all groups need, for scrolling.
fn content_height(groups: &[RailGroup]) -> f32 {
    groups.iter().map(|group| GROUP_TITLE_HEIGHT + group.entries.len() as f32 * ENTRY_HEIGHT + GROUP_GAP).sum::<f32>()
        + GROUP_GAP
}

impl Frame<'_> {
    /// Draws the rail in the rectangle `(x, y)` of the given `height`; its width follows
    /// `collapsed`. `selected` is the id of the current entry.
    #[allow(clippy::too_many_arguments)]
    pub fn nav_rail(
        &mut self,
        id: &str,
        x: f32,
        y: f32,
        height: f32,
        groups: &[RailGroup],
        selected: &str,
        collapsed: bool,
    ) -> RailResponse {
        let palette = self.palette();
        let width = rail_width(collapsed);
        self.fill_rect(x, y, width, height, 0.0, palette.surface);
        self.fill_rect(x + width - 1.0, y, 1.0, height, 0.0, palette.outline_variant);
        let mut response = RailResponse::default();

        let list_height = height - TOGGLE_HEIGHT - GROUP_GAP;
        let scroll_id = format!("{id}:scroll");
        let offset = self.begin_scroll(&scroll_id, x, y, width - 1.0, list_height);
        let mut row_y = y + GROUP_GAP - offset;
        for group in groups {
            if collapsed {
                self.fill_rect(
                    x + 14.0,
                    row_y + GROUP_TITLE_HEIGHT / 2.0,
                    width - 28.0 - 1.0,
                    1.0,
                    0.0,
                    palette.outline_variant,
                );
            } else {
                let title_options = TextOptions::new()
                    .size(11.0)
                    .bold()
                    .color(palette.on_surface_variant)
                    .middle_of(GROUP_TITLE_HEIGHT);
                self.text(&group.title.to_uppercase(), x + ENTRY_INSET + 10.0, row_y, title_options);
            }
            row_y += GROUP_TITLE_HEIGHT;
            for entry in &group.entries {
                if self.rail_entry(id, entry, x, row_y, width - 1.0, collapsed, entry.id == selected) {
                    response.clicked = Some(entry.id.to_string());
                }
                row_y += ENTRY_HEIGHT;
            }
            row_y += GROUP_GAP;
        }
        self.end_scroll(&scroll_id, content_height(groups), &ScrollbarStyle::default());

        // The collapse button stays at the bottom, outside the scrolling list.
        let toggle_y = y + height - TOGGLE_HEIGHT - 4.0;
        self.fill_rect(x + 8.0, toggle_y - 4.0, width - 17.0, 1.0, 0.0, palette.outline_variant);
        let toggle_id = format!("{id}:toggle");
        let label = if collapsed { "Expand menu" } else { "Collapse menu" };
        let region = self.ui.region(
            &toggle_id,
            x + ENTRY_INSET,
            toggle_y,
            width - 2.0 * ENTRY_INSET - 1.0,
            TOGGLE_HEIGHT,
            RegionOptions::hand().with_tooltip(Some(label)),
        );
        if region.hovered {
            self.fill_rect(
                x + ENTRY_INSET,
                toggle_y,
                width - 2.0 * ENTRY_INSET - 1.0,
                TOGGLE_HEIGHT,
                8.0,
                with_alpha(palette.on_surface, 0.06),
            );
        }
        let icon = if collapsed { "last_page" } else { "first_page" };
        self.icon(
            icon,
            x + ENTRY_INSET + 12.0,
            toggle_y + (TOGGLE_HEIGHT - 20.0) / 2.0,
            20.0,
            palette.on_surface_variant,
        );
        if !collapsed {
            let options = TextOptions::new().color(palette.on_surface_variant).middle_of(TOGGLE_HEIGHT);
            self.text(label, x + ENTRY_INSET + 44.0, toggle_y, options);
        }
        response.toggled = region.clicked;
        response
    }

    /// One entry; true when clicked.
    #[allow(clippy::too_many_arguments)]
    fn rail_entry(
        &mut self,
        rail_id: &str,
        entry: &RailEntry,
        x: f32,
        y: f32,
        rail_width: f32,
        collapsed: bool,
        selected: bool,
    ) -> bool {
        let palette = self.palette();
        let entry_x = x + ENTRY_INSET;
        let entry_width = rail_width - 2.0 * ENTRY_INSET;
        let tooltip = collapsed.then_some(entry.label);
        let region = self.ui.region(
            &format!("{rail_id}:{}", entry.id),
            entry_x,
            y,
            entry_width,
            ENTRY_HEIGHT,
            RegionOptions::hand().with_tooltip(tooltip),
        );
        if selected {
            self.fill_rect(entry_x, y, entry_width, ENTRY_HEIGHT, 8.0, palette.secondary_container);
        } else if region.hovered {
            self.fill_rect(entry_x, y, entry_width, ENTRY_HEIGHT, 8.0, with_alpha(palette.on_surface, 0.06));
        }
        let fade = if entry.dimmed { 0.5 } else { 1.0 };
        let foreground = with_alpha(if selected { palette.on_secondary_container } else { palette.on_surface }, fade);
        let icon_color =
            with_alpha(if selected { palette.on_secondary_container } else { palette.on_surface_variant }, fade);
        let icon_x = if collapsed { entry_x + (entry_width - 20.0) / 2.0 } else { entry_x + 12.0 };
        self.icon(entry.icon, icon_x, y + (ENTRY_HEIGHT - 20.0) / 2.0, 20.0, icon_color);
        if collapsed {
            // A problems badge shrinks to a dot on the icon.
            if let Some(RailBadge::Problems(count)) = &entry.badge
                && *count > 0
            {
                self.dot(icon_x + 20.0, y + 8.0, 4.0, palette.error);
            }
            return region.clicked;
        }
        let mut text_right = entry_x + entry_width - 10.0;
        if let Some(badge) = &entry.badge {
            let (text, color) = match badge {
                RailBadge::Count(count) => (count.to_string(), palette.on_surface_variant),
                RailBadge::Text(text) => ((*text).to_string(), palette.on_surface_variant),
                RailBadge::Problems(count) => (count.to_string(), palette.error),
            };
            let badge_width = self.text_width(&text, 12.0, Weight::Medium);
            text_right -= badge_width;
            let options = TextOptions::new().size(12.0).medium().color(with_alpha(color, fade)).middle_of(ENTRY_HEIGHT);
            self.text(&text, text_right, y, options);
            text_right -= 8.0;
        }
        let label_options = TextOptions::new()
            .color(foreground)
            .medium()
            .middle_of(ENTRY_HEIGHT)
            .width(text_right - (entry_x + 44.0))
            .ellipsis();
        self.text(entry.label, entry_x + 44.0, y, label_options);
        region.clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> RailEntry<'_> {
        RailEntry { id, icon: "settings", label: id, badge: None, dimmed: false }
    }

    #[test]
    fn width_follows_collapsed_state() {
        assert_eq!(rail_width(false), RAIL_EXPANDED_WIDTH);
        assert_eq!(rail_width(true), RAIL_COLLAPSED_WIDTH);
    }

    #[test]
    fn content_height_counts_titles_entries_and_gaps() {
        let groups = vec![
            RailGroup { title: "A", entries: vec![entry("a"), entry("b")] },
            RailGroup { title: "B", entries: vec![entry("c")] },
        ];
        let expected = (GROUP_TITLE_HEIGHT * 2.0) + ENTRY_HEIGHT * 3.0 + GROUP_GAP * 3.0;
        assert_eq!(content_height(&groups), expected);
    }
}
