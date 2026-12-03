//! Cards revealed to this player from another player's hand (right-click a card in hand >
//! Reveal to...). Each shows as a window on the left of the screen, "<name> revealed card from
//! hand.", with the card itself large on the right, until the player dismisses it. Reveals that
//! arrive while one is showing wait their turn.

use gametable_core::card_reveal::CardReveal;

use crate::app::Frame;
use crate::graphics::draw_list::Color;
use crate::sound::SoundEffect;
use crate::table::card_render::PreviewFace;
use crate::table::screen::TableScreen;
use crate::ui::draw::TextOptions;
use crate::ui::theme::{Weight, fixed};
use crate::ui::widgets::ButtonOptions;

const WINDOW_WIDTH: f32 = 420.0;
const WINDOW_PADDING: f32 = 24.0;
const HEADING_SIZE: f32 = 20.0;
const DETAIL_SIZE: f32 = 15.0;
const DISMISS_BUTTON_HEIGHT: f32 = 40.0;
/// The strip in the revealer's colour down the window's left edge.
const COLOR_STRIP_WIDTH: f32 = 6.0;
const FADE_IN_SECONDS: f64 = 0.2;
/// Reveals kept waiting at most; the oldest waiting one is dropped past this.
const MOST_REVEALS_WAITING: usize = 16;

/// A reveal on screen or waiting for the ones before it to be dismissed.
pub(super) struct ShowingCardReveal {
    pub reveal: CardReveal,
    /// When it came to the front (`None` while waiting), for the fade-in.
    pub shown_since: Option<f64>,
}

/// The window's left edge: centred in the left half of the screen, as the card is in the right.
fn window_left(screen_width: f32) -> f32 {
    (screen_width * 0.25 - WINDOW_WIDTH / 2.0).max(16.0)
}

/// The second line: who else saw it.
fn audience_text(reveal: &CardReveal) -> &'static str {
    if reveal.shown_to_player_id.is_some() { "Shown only to you" } else { "Shown to everyone" }
}

fn waiting_text(waiting: usize) -> Option<String> {
    match waiting {
        0 => None,
        1 => Some("1 more reveal waiting".to_string()),
        count => Some(format!("{count} more reveals waiting")),
    }
}

impl TableScreen {
    /// How many revealed cards are showing or waiting to (for scripted UI checks).
    pub fn card_reveals_showing_count(&self) -> usize {
        self.card_reveals_showing.len()
    }

    /// Takes the reveals the session received and lines them up to show.
    pub(super) fn show_received_card_reveals(&mut self, frame: &mut Frame) {
        let received = self.backend_mut().session_mut().take_card_reveals_to_show();
        for reveal in received {
            if self.card_reveals_showing.len() >= MOST_REVEALS_WAITING {
                self.card_reveals_showing.remove(1);
            }
            self.card_reveals_showing.push_back(ShowingCardReveal { reveal, shown_since: None });
        }
        if let Some(front) = self.card_reveals_showing.front_mut()
            && front.shown_since.is_none()
        {
            front.shown_since = Some(frame.time);
            frame.sounds.play(SoundEffect::PlayCard);
        }
    }

    /// The front reveal's window and card; the Dismiss button moves on to the next.
    pub(super) fn draw_card_reveal(&mut self, frame: &mut Frame) {
        let Some(front) = self.card_reveals_showing.front() else { return };
        let reveal = front.reveal.clone();
        let fade_in = front
            .shown_since
            .map_or(1.0, |shown_since| ((frame.time - shown_since) / FADE_IN_SECONDS).clamp(0.0, 1.0) as f32);
        let waiting = self.card_reveals_showing.len() - 1;
        let (screen_width, screen_height) = frame.ui.screen_size();

        // The card, large, in the right half (as the Space preview places it with the mouse on the left).
        if let Some(definition) = self.definition(&reveal.definition_id) {
            let faces =
                [PreviewFace { definition: Some(definition), face_up: true, orientation: definition.orientation }];
            frame.draw_card_preview(
                &faces,
                &self.game.card_backs,
                screen_width,
                screen_height,
                0.0,
                self.game.scenario_card_back_id.as_deref(),
            );
        }

        let text_width = WINDOW_WIDTH - 2.0 * WINDOW_PADDING;
        let heading = reveal.heading();
        let heading_height = frame.text_height(&heading, text_width, HEADING_SIZE, Weight::Medium);
        let waiting_line = waiting_text(waiting);
        let detail_lines = if waiting_line.is_some() { 2.0 } else { 1.0 };
        let window_height = WINDOW_PADDING
            + heading_height
            + 8.0
            + detail_lines * (DETAIL_SIZE + 6.0)
            + 16.0
            + DISMISS_BUTTON_HEIGHT
            + WINDOW_PADDING;
        let left = window_left(screen_width);
        let top = (screen_height / 2.0 - window_height / 2.0).max(0.0);
        // Clicks on the window don't reach the table under it.
        frame.ui.cover(left, top, WINDOW_WIDTH, window_height);
        frame.shadow(left, top, WINDOW_WIDTH, window_height, 16.0, 0.5 * fade_in);
        frame.fill_rect(
            left,
            top,
            WINDOW_WIDTH,
            window_height,
            16.0,
            fixed::OVERLAY_PANEL.with_alpha_multiplied(fade_in),
        );
        let revealer_color = self.arrow_color(Some(&reveal.revealer_id));
        let strip = Color { alpha: fade_in, ..revealer_color };
        frame.fill_rect(left, top + 16.0, COLOR_STRIP_WIDTH, window_height - 32.0, COLOR_STRIP_WIDTH / 2.0, strip);

        let white = Color::rgba(1.0, 1.0, 1.0, fade_in);
        let faint = Color::rgba(1.0, 1.0, 1.0, 0.6 * fade_in);
        let x = left + WINDOW_PADDING;
        let mut y = top + WINDOW_PADDING;
        frame.text(&heading, x, y, TextOptions::new().size(HEADING_SIZE).medium().color(white).width(text_width));
        y += heading_height + 8.0;
        let detail = TextOptions::new().size(DETAIL_SIZE).color(faint).width(text_width);
        frame.text(audience_text(&reveal), x, y, detail);
        y += DETAIL_SIZE + 6.0;
        if let Some(waiting_line) = waiting_line {
            frame.text(&waiting_line, x, y, detail);
            y += DETAIL_SIZE + 6.0;
        }
        y += 16.0;
        let dismiss =
            ButtonOptions { id: Some("table:cardReveal:dismiss"), icon: Some("check"), ..ButtonOptions::default() };
        if frame.button("Dismiss", x, y, Some(text_width), Some(DISMISS_BUTTON_HEIGHT), &dismiss) {
            self.card_reveals_showing.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_sits_in_the_left_half() {
        let left = window_left(1920.0);
        assert!(left + WINDOW_WIDTH <= 960.0);
        assert_eq!(left + WINDOW_WIDTH / 2.0, 480.0);
        assert_eq!(window_left(600.0), 16.0, "a narrow window keeps a margin");
    }

    #[test]
    fn it_says_who_else_saw_the_card_and_how_many_wait() {
        let mut reveal = CardReveal {
            revealer_id: "ann".into(),
            revealer_name: "Ann".into(),
            definition_id: "luke".into(),
            shown_to_player_id: None,
        };
        assert_eq!(audience_text(&reveal), "Shown to everyone");
        reveal.shown_to_player_id = Some("bob".into());
        assert_eq!(audience_text(&reveal), "Shown only to you");
        assert_eq!(waiting_text(0), None);
        assert_eq!(waiting_text(1).as_deref(), Some("1 more reveal waiting"));
        assert_eq!(waiting_text(3).as_deref(), Some("3 more reveals waiting"));
    }
}
