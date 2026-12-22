//! Help for new players at the table: a one-page cheat sheet (`?` or F10) and a hint strip shown
//! until it is dismissed once. The full list of controls stays in the Controls dialog.

use crate::app::Frame;
use crate::ui::draw::TextOptions;
use crate::ui::overlays::{DialogAction, DialogResponse, DialogSpec};
use crate::ui::widgets::{ButtonOptions, ButtonVariant};

/// Settings key remembering that the hint strip was dismissed.
const HINT_DISMISSED_KEY: &str = "table_hint_dismissed";

const KEY_COLUMN_WIDTH: f32 = 150.0;
const ROW_HEIGHT: f32 = 26.0;
const SECTION_GAP: f32 = 14.0;

/// What a quick-help sheet frame reports.
#[derive(Debug, PartialEq, Eq)]
pub enum QuickHelpResponse {
    Open,
    Closed,
    ShowFullControls,
}

/// One heading with its key and effect rows.
struct HelpSection {
    heading: &'static str,
    rows: &'static [(&'static str, &'static str)],
}

const SECTIONS: &[HelpSection] = &[
    HelpSection {
        heading: "Cards",
        rows: &[
            ("Drag", "Move a card, or peel the top card off a pile"),
            ("Right-click", "Menu for whatever is under the mouse: send, flip, give, search"),
            ("Hold Space", "Large preview of the hovered card"),
            ("F", "Flip the hovered card"),
            ("Q / E", "Turn the hovered card left / right (Ctrl for half turns)"),
            ("X", "Send the hovered card to your discard"),
            ("1 - 9", "Draw that many cards from the hovered pile or zone"),
        ],
    },
    HelpSection {
        heading: "Table",
        rows: &[
            ("Mouse wheel", "Zoom in and out"),
            ("Middle drag, W A S D", "Pan your view"),
            ("Home or H", "Reset the view"),
            ("Drag on empty felt", "Box select (Shift adds, Ctrl + click toggles)"),
            ("Tab + click", "Ping a spot for everyone"),
            ("R", "Roll the hovered or selected dice"),
        ],
    },
    HelpSection {
        heading: "Panels",
        rows: &[
            ("Esc", "Clear the selection, or open the Game Menu"),
            ("C / Enter", "Chat / quick message"),
            ("L", "Game log"),
            ("Ctrl + R", "Rulebook and documents"),
            ("Ctrl + Z", "Undo the last action (practice games)"),
            ("? or F10", "This help"),
        ],
    },
];

/// Height of the sheet's content: three sections of heading plus rows.
fn content_height() -> f32 {
    SECTIONS.iter().map(|section| ROW_HEIGHT + section.rows.len() as f32 * ROW_HEIGHT + SECTION_GAP).sum()
}

/// One frame of the cheat sheet dialog.
pub fn show_quick_help(frame: &mut Frame) -> QuickHelpResponse {
    let actions = [DialogAction::text("All Controls..."), DialogAction::filled("Done")];
    let spec = DialogSpec { title: Some("Quick Help"), width: 640.0, actions: &actions, ..DialogSpec::default() };
    let response = frame.dialog("table:quickhelp", &spec, |frame, x, y, width| {
        let palette = frame.palette();
        let mut row_y = y;
        for section in SECTIONS {
            frame.text(section.heading, x, row_y, TextOptions::new().bold().color(palette.primary));
            row_y += ROW_HEIGHT;
            for (keys, effect) in section.rows {
                frame.text(keys, x, row_y, TextOptions::new().medium().width(KEY_COLUMN_WIDTH));
                let effect_options =
                    TextOptions::new().width(width - KEY_COLUMN_WIDTH).ellipsis().color(palette.on_surface_variant);
                frame.text(effect, x + KEY_COLUMN_WIDTH, row_y, effect_options);
                row_y += ROW_HEIGHT;
            }
            row_y += SECTION_GAP;
        }
        content_height()
    });
    match response {
        DialogResponse::Open => QuickHelpResponse::Open,
        DialogResponse::Action(0) => QuickHelpResponse::ShowFullControls,
        _ => QuickHelpResponse::Closed,
    }
}

/// True for the keys that open the cheat sheet: `?` (Shift + `/`) and F10.
pub fn is_help_key(key: &str, shift_held: bool) -> bool {
    key == "f10" || (key == "/" && shift_held)
}

/// A small strip at the top of the table for players who have not dismissed it yet. Returns true when
/// the player asked for the full help sheet.
pub fn draw_first_time_hint(frame: &mut Frame, table_x: f32, table_y: f32, table_width: f32) -> bool {
    if frame.settings.flag(HINT_DISMISSED_KEY) == Some(true) {
        return false;
    }
    let palette = frame.palette();
    let message = "New here?  Right-click for menus  ·  hold Space to read a card  ·  ? for every key";
    let strip_width = (table_width - 32.0).clamp(280.0, 820.0);
    let strip_height = 44.0;
    let strip_x = table_x + (table_width - strip_width) / 2.0;
    let strip_y = table_y + 12.0;
    frame.fill_rect(strip_x, strip_y, strip_width, strip_height, 22.0, palette.surface_container_high);
    let buttons_width = 190.0;
    let text_options = TextOptions::new().width(strip_width - buttons_width - 32.0).middle_of(strip_height).ellipsis();
    frame.text(message, strip_x + 16.0, strip_y, text_options);
    let mut open_help = false;
    let help_options = ButtonOptions { id: Some("table:hint:help"), ..ButtonOptions::variant(ButtonVariant::Text) };
    if frame.button(
        "All keys",
        strip_x + strip_width - buttons_width,
        strip_y + 2.0,
        Some(92.0),
        Some(40.0),
        &help_options,
    ) {
        open_help = true;
    }
    let dismiss_options =
        ButtonOptions { id: Some("table:hint:dismiss"), ..ButtonOptions::variant(ButtonVariant::Text) };
    if frame.button("Got it", strip_x + strip_width - 94.0, strip_y + 2.0, Some(88.0), Some(40.0), &dismiss_options) {
        frame.settings.set(HINT_DISMISSED_KEY, true);
    }
    open_help
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn question_mark_and_f10_open_the_sheet() {
        assert!(is_help_key("/", true));
        assert!(is_help_key("f10", false));
        assert!(!is_help_key("/", false));
        assert!(!is_help_key("f1", false));
    }

    #[test]
    fn every_section_has_rows() {
        assert!(SECTIONS.iter().all(|section| !section.rows.is_empty()));
        assert!(content_height() > 0.0);
    }
}
