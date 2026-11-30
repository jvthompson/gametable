//! A list of suggestions popped up under a focused text field: Up/Down move the highlight
//! (wrapping), Enter or a click picks one. Used by the card search's `:field` autocomplete and
//! the card Dice search in the game definition editor.

use crate::app::Frame;
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::theme::with_alpha;
use crate::ui::widgets::ScrollbarStyle;

pub const SUGGESTION_HEIGHT: f32 = 36.0;
/// Rows shown before the list scrolls.
pub const SUGGESTIONS_VISIBLE: usize = 6;

#[derive(Default)]
struct SuggestionState {
    /// The highlighted row (0-based).
    highlighted: usize,
    last_typed: Option<String>,
    /// Scroll the highlighted row into view (after a keyboard move).
    follow: bool,
}

impl Frame<'_> {
    /// Shows `labels` in a popup whose top-left is `x, y` (flipped above the field when it would
    /// run off the bottom of the screen). The caller only calls this while `field_id` has focus.
    /// `typed` is what the field holds: when it changes the highlight goes back to the first
    /// row. Returns the index of the row picked this frame.
    pub fn suggestion_popup(
        &mut self,
        field_id: &str,
        typed: &str,
        labels: &[String],
        x: f32,
        y: f32,
        width: f32,
    ) -> Option<usize> {
        if labels.is_empty() {
            return None;
        }
        let suggestion_id = format!("{field_id}:suggest");
        let scroll_id = format!("{field_id}:suggest:scroll");
        let suggestion = self.ui.state::<SuggestionState>(&suggestion_id);
        let restart = suggestion.last_typed.as_deref() != Some(typed);
        if restart {
            suggestion.highlighted = 0;
            suggestion.last_typed = Some(typed.to_string());
        }
        suggestion.highlighted = suggestion.highlighted.min(labels.len() - 1);
        if restart {
            self.ui.scroll_to(&scroll_id, 0.0);
        }

        let mut picked: Option<usize> = None;
        let keys = self.ui.input.keys.clone();
        let suggestion = self.ui.state::<SuggestionState>(&suggestion_id);
        for key_press in keys {
            match key_press.key {
                "down" => {
                    suggestion.highlighted =
                        if suggestion.highlighted + 1 < labels.len() { suggestion.highlighted + 1 } else { 0 };
                    suggestion.follow = true;
                }
                "up" => {
                    suggestion.highlighted =
                        if suggestion.highlighted > 0 { suggestion.highlighted - 1 } else { labels.len() - 1 };
                    suggestion.follow = true;
                }
                "return" | "kpenter" => picked = Some(suggestion.highlighted),
                _ => {}
            }
        }

        let list_height = labels.len().min(SUGGESTIONS_VISIBLE) as f32 * SUGGESTION_HEIGHT;
        let popup_height = list_height + 8.0;
        let (screen_width, screen_height) = self.ui.screen_size();
        let (mut popup_x, mut popup_y) = (x, y);
        if popup_y + popup_height > screen_height - 8.0 {
            popup_y = (y - popup_height - 48.0).max(8.0);
        }
        if popup_x + width > screen_width - 8.0 {
            popup_x = screen_width - 8.0 - width;
        }
        self.overlay(|frame| {
            frame.ui.cover(-1e9, -1e9, 2e9, 2e9);
            // A click inside the popup keeps the field focused (like a click on the field), so
            // the release can pick a row.
            if frame.ui.mouse_pressed(1) && frame.ui.hover_ignoring_layer(popup_x, popup_y, width, popup_height) {
                frame.ui.focus_hit_this_frame = true;
            }
            let palette = frame.palette();
            frame.shadow(popup_x, popup_y, width, popup_height, 4.0, 2.0);
            frame.fill_rect(popup_x, popup_y, width, popup_height, 4.0, palette.surface_container);
            // Keep the keyboard-highlighted row in view.
            let suggestion = frame.ui.state::<SuggestionState>(&suggestion_id);
            if suggestion.follow {
                suggestion.follow = false;
                let top = suggestion.highlighted as f32 * SUGGESTION_HEIGHT;
                let bottom = top + SUGGESTION_HEIGHT;
                let current = frame.ui.scroll_offset(&scroll_id);
                if top < current {
                    frame.ui.scroll_to(&scroll_id, top);
                } else if bottom > current + list_height {
                    frame.ui.scroll_to(&scroll_id, bottom - list_height);
                }
            }
            let offset = frame.begin_scroll(&scroll_id, popup_x, popup_y + 4.0, width, list_height);
            let mut row_y = popup_y + 4.0 - offset;
            for (index, label) in labels.iter().enumerate() {
                let row_id = format!("{field_id}:sg{}", index + 1);
                let region = frame.ui.region(&row_id, popup_x, row_y, width, SUGGESTION_HEIGHT, RegionOptions::hand());
                let highlighted = frame.ui.state::<SuggestionState>(&suggestion_id).highlighted;
                if region.hovered {
                    frame.ui.state::<SuggestionState>(&suggestion_id).highlighted = index;
                    frame.fill_rect(
                        popup_x,
                        row_y,
                        width,
                        SUGGESTION_HEIGHT,
                        0.0,
                        with_alpha(palette.on_surface, 0.08),
                    );
                } else if index == highlighted {
                    frame.fill_rect(popup_x, row_y, width, SUGGESTION_HEIGHT, 0.0, with_alpha(palette.primary, 0.12));
                }
                let options = TextOptions::new()
                    .width(width - 24.0)
                    .middle_of(SUGGESTION_HEIGHT)
                    .ellipsis()
                    .color(palette.on_surface);
                frame.text(label, popup_x + 12.0, row_y, options);
                if region.clicked {
                    picked = Some(index);
                }
                row_y += SUGGESTION_HEIGHT;
            }
            frame.end_scroll(&scroll_id, labels.len() as f32 * SUGGESTION_HEIGHT, &ScrollbarStyle::default());
        });
        picked
    }
}
