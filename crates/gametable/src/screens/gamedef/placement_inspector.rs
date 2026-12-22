//! The Scenarios placement inspector: a list of everything the scenario puts on the table (cards,
//! tokens and zones) to pick from, and the picked item's position, turn and face as typed numbers.
//! Clicking items on the canvas still works; this is for the ones that are hard to hit or hidden under
//! others, and for exact positions.

use gametable_core::models::{GameDefinition, Scenario};

use crate::app::Frame;
use crate::screens::gamedef::common::{FIELD_HEIGHT, GAP, TypedText};
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::with_alpha;
use crate::ui::widgets::{ScrollbarStyle, ToggleOptions};

/// How wide the inspector is.
pub const INSPECTOR_WIDTH: f32 = 300.0;
/// The window width from which the inspector shows beside the canvas.
pub const INSPECTOR_MINIMUM_WINDOW_WIDTH: f32 = 900.0;

const ROW_HEIGHT: f32 = 32.0;
/// The most of the panel the item list takes before it scrolls.
const LIST_SHARE: f32 = 0.5;

/// Which placed items are selected (at most one of the three is set at a time).
pub struct PlacementSelection<'a> {
    pub card: &'a mut Option<usize>,
    pub token: &'a mut Option<usize>,
    pub zone: &'a mut Option<String>,
}

impl PlacementSelection<'_> {
    fn clear(&mut self) {
        *self.card = None;
        *self.token = None;
        *self.zone = None;
    }
}

/// A fraction of the table (0 to 1) as the percent the inspector shows.
pub fn fraction_to_percent(fraction: f64) -> f64 {
    (fraction * 1000.0).round() / 10.0
}

/// Typed percent back to a fraction, kept on the table.
pub fn percent_to_fraction(percent: f64) -> f64 {
    (percent / 100.0).clamp(0.0, 1.0)
}

/// Quarter turns (0.5 allowed) as degrees.
pub fn turns_to_degrees(turns: f64) -> f64 {
    turns * 90.0
}

/// Degrees to quarter turns, in the 45 degree steps the editor rotates by.
pub fn degrees_to_turns(degrees: f64) -> f64 {
    ((degrees / 45.0).round() * 45.0) / 90.0
}

/// A number's text without a pointless ".0".
fn number_text(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 { format!("{}", value.round() as i64) } else { format!("{value}") }
}

/// A numeric text field that keeps what is being typed between frames; `value` changes only once the
/// text parses. Returns true when it changed.
fn number_field(frame: &mut Frame, id: &str, label: &str, x: f32, y: f32, width: f32, value: &mut f64) -> bool {
    let state_id = format!("{id}:text");
    let mut text = match frame.ui.state::<TypedText>(&state_id).0.take() {
        Some(text) if text.parse::<f64>().ok() == Some(*value) => text,
        Some(text) if text.is_empty() || text == "-" || text.ends_with('.') => text,
        _ => number_text(*value),
    };
    let filter = |candidate: &str| {
        let mut seen_dot = false;
        candidate.char_indices().all(|(index, character)| match character {
            '.' if !seen_dot => {
                seen_dot = true;
                true
            }
            '-' => index == 0,
            other => other.is_ascii_digit(),
        })
    };
    let options = TextFieldOptions { filter: Some(&filter), ..TextFieldOptions::label(label) };
    frame.text_field(id, x, y, width, &mut text, &options);
    let mut changed = false;
    if let Ok(typed) = text.parse::<f64>()
        && typed != *value
    {
        *value = typed;
        changed = true;
    }
    frame.ui.state::<TypedText>(&state_id).0 = Some(text);
    changed
}

/// Draws the inspector in `(x, y, width, height)` for the scenario at `scenario_key`.
#[allow(clippy::too_many_arguments)]
pub fn draw_placement_inspector(
    frame: &mut Frame,
    scenario: &mut Scenario,
    game: &GameDefinition,
    selection: &mut PlacementSelection,
    id: &str,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) {
    let palette = frame.palette();
    frame.fill_rect(x, y, width, height, 8.0, palette.surface);
    let pad = 12.0;
    let (inner_x, inner_width) = (x + pad, width - 2.0 * pad);
    let item_count = scenario.placements.len() + scenario.token_placements.len() + scenario.zone_placements.len();
    let heading = format!("On the table  ·  {item_count}");
    frame.text(&heading, inner_x, y + pad, TextOptions::new().size(12.0).bold().color(palette.on_surface_variant));

    // The list of placed things.
    let list_y = y + pad + 24.0;
    let list_height = ((height - pad - 24.0) * LIST_SHARE).min(item_count as f32 * ROW_HEIGHT).max(ROW_HEIGHT);
    let mut picked: Option<Picked> = None;
    if item_count == 0 {
        let options = TextOptions::new().width(inner_width).size(13.0).color(palette.on_surface_variant);
        frame.text("Nothing is placed yet. Use Add... above, or right-click the table.", inner_x, list_y, options);
    } else {
        let scroll_id = format!("{id}:list");
        let offset = frame.begin_scroll(&scroll_id, x, list_y, width, list_height);
        let mut row_y = list_y - offset;
        let mut row = |frame: &mut Frame,
                       key: String,
                       icon: &str,
                       label: &str,
                       selected: bool,
                       picked_value: Picked| {
            if row_y + ROW_HEIGHT >= list_y && row_y <= list_y + list_height {
                let region = frame.ui.region(&key, inner_x, row_y, inner_width, ROW_HEIGHT, RegionOptions::hand());
                if selected {
                    frame.fill_rect(inner_x, row_y, inner_width, ROW_HEIGHT, 6.0, palette.secondary_container);
                } else if region.hovered {
                    frame.fill_rect(inner_x, row_y, inner_width, ROW_HEIGHT, 6.0, with_alpha(palette.on_surface, 0.08));
                }
                frame.icon(icon, inner_x + 8.0, row_y + (ROW_HEIGHT - 18.0) / 2.0, 18.0, palette.on_surface_variant);
                let options = TextOptions::new().width(inner_width - 40.0).middle_of(ROW_HEIGHT).ellipsis();
                frame.text(label, inner_x + 34.0, row_y, options);
                if region.clicked {
                    picked = Some(picked_value);
                }
            }
            row_y += ROW_HEIGHT;
        };
        for (index, placement) in scenario.placements.iter().enumerate() {
            let title =
                game.card_by_id(&placement.definition_id).map_or(placement.definition_id.as_str(), |c| &c.card_title);
            let selected = *selection.card == Some(index);
            row(frame, format!("{id}:card:{index}"), "style", title, selected, Picked::Card(index));
        }
        for (index, token) in scenario.token_placements.iter().enumerate() {
            let name = token.image_path.rsplit(['/', '\\']).next().unwrap_or(&token.image_path);
            let selected = *selection.token == Some(index);
            row(frame, format!("{id}:token:{index}"), "toll", name, selected, Picked::Token(index));
        }
        for placement in &scenario.zone_placements {
            let name = scenario
                .zones
                .iter()
                .find(|zone| zone.id == placement.zone_id)
                .map_or(placement.zone_id.as_str(), |zone| &zone.name);
            let selected = selection.zone.as_deref() == Some(placement.zone_id.as_str());
            row(
                frame,
                format!("{id}:zone:{}", placement.zone_id),
                "dashboard",
                name,
                selected,
                Picked::Zone(placement.zone_id.clone()),
            );
        }
        frame.end_scroll(&scroll_id, item_count as f32 * ROW_HEIGHT, &ScrollbarStyle::default());
    }
    if let Some(picked) = picked {
        selection.clear();
        match picked {
            Picked::Card(index) => *selection.card = Some(index),
            Picked::Token(index) => *selection.token = Some(index),
            Picked::Zone(zone_id) => *selection.zone = Some(zone_id),
        }
    }

    // The picked item's numbers.
    let form_y = list_y + list_height + 16.0;
    frame.divider(x, form_y - 8.0, width, None);
    let half = (inner_width - GAP) / 2.0;
    let mut row_y = form_y;
    if let Some(index) = *selection.card
        && let Some(placement) = scenario.placements.get_mut(index)
    {
        let title = game.card_by_id(&placement.definition_id).map_or("Card", |card| card.card_title.as_str());
        frame.text(title, inner_x, row_y, TextOptions::new().bold().width(inner_width).ellipsis());
        row_y += 28.0;
        edit_position(frame, id, inner_x, &mut row_y, half, &mut placement.x, &mut placement.y);
        edit_rotation(frame, id, inner_x, &mut row_y, half, &mut placement.rotation_turns);
        let options = ToggleOptions::label("Face up");
        placement.face_up = frame.checkbox(&format!("{id}:faceup"), inner_x, row_y, placement.face_up, &options);
    } else if let Some(index) = *selection.token
        && let Some(token) = scenario.token_placements.get_mut(index)
    {
        let name = token.image_path.rsplit(['/', '\\']).next().unwrap_or(&token.image_path).to_string();
        frame.text(&name, inner_x, row_y, TextOptions::new().bold().width(inner_width).ellipsis());
        row_y += 28.0;
        edit_position(frame, id, inner_x, &mut row_y, half, &mut token.x, &mut token.y);
        edit_rotation(frame, id, inner_x, &mut row_y, half, &mut token.rotation_turns);
    } else if let Some(zone_id) = selection.zone.clone()
        && let Some(placement) = scenario.zone_placements.iter_mut().find(|placement| placement.zone_id == zone_id)
    {
        let name =
            scenario.zones.iter().find(|zone| zone.id == zone_id).map_or(zone_id.as_str(), |zone| zone.name.as_str());
        frame.text(name, inner_x, row_y, TextOptions::new().bold().width(inner_width).ellipsis());
        row_y += 28.0;
        edit_position(frame, id, inner_x, &mut row_y, half, &mut placement.x, &mut placement.y);
        let mut percent = fraction_to_percent(placement.scale);
        if number_field(frame, &format!("{id}:scale"), "Scale (%)", inner_x, row_y, half, &mut percent) && percent > 0.0
        {
            placement.scale = percent / 100.0;
        }
    } else {
        let options = TextOptions::new().width(inner_width).size(13.0).color(palette.on_surface_variant);
        frame.text(
            "Pick something above, or click it on the table, to set its exact position.",
            inner_x,
            row_y,
            options,
        );
    }
}

enum Picked {
    Card(usize),
    Token(usize),
    Zone(String),
}

/// X and Y as percents of the table, side by side. Advances `row_y`.
fn edit_position(
    frame: &mut Frame,
    id: &str,
    x: f32,
    row_y: &mut f32,
    half: f32,
    fraction_x: &mut f64,
    fraction_y: &mut f64,
) {
    let mut percent_x = fraction_to_percent(*fraction_x);
    if number_field(frame, &format!("{id}:x"), "X (%)", x, *row_y, half, &mut percent_x) {
        *fraction_x = percent_to_fraction(percent_x);
    }
    let mut percent_y = fraction_to_percent(*fraction_y);
    if number_field(frame, &format!("{id}:y"), "Y (%)", x + half + GAP, *row_y, half, &mut percent_y) {
        *fraction_y = percent_to_fraction(percent_y);
    }
    *row_y += FIELD_HEIGHT + GAP;
}

/// The turn in degrees (steps of 45). Advances `row_y`.
fn edit_rotation(frame: &mut Frame, id: &str, x: f32, row_y: &mut f32, half: f32, turns: &mut f64) {
    let mut degrees = turns_to_degrees(*turns);
    if number_field(frame, &format!("{id}:rotation"), "Rotation (°)", x, *row_y, half, &mut degrees) {
        *turns = degrees_to_turns(degrees);
    }
    *row_y += FIELD_HEIGHT + GAP;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_round_trip_as_percent() {
        assert_eq!(fraction_to_percent(0.5), 50.0);
        assert_eq!(fraction_to_percent(0.12345), 12.3);
        assert_eq!(percent_to_fraction(50.0), 0.5);
        assert_eq!(percent_to_fraction(-5.0), 0.0, "kept on the table");
        assert_eq!(percent_to_fraction(130.0), 1.0);
    }

    #[test]
    fn rotation_snaps_to_the_45_degree_steps_the_editor_uses() {
        assert_eq!(turns_to_degrees(1.0), 90.0);
        assert_eq!(turns_to_degrees(0.5), 45.0);
        assert_eq!(degrees_to_turns(90.0), 1.0);
        assert_eq!(degrees_to_turns(50.0), 0.5);
        assert_eq!(degrees_to_turns(-90.0), -1.0);
        assert_eq!(degrees_to_turns(0.0), 0.0);
    }

    #[test]
    fn picking_a_row_selects_that_item_and_clears_the_others() {
        use gametable_core::models::{CardDefinition, ScenarioPlacement, ScenarioTokenPlacement};

        let mut game = GameDefinition::new("g", "Game");
        game.cards_mut().push(CardDefinition::new("a", "Alpha"));
        let mut scenario = Scenario::new("s", "Scenario");
        scenario.placements.push(ScenarioPlacement::new("a", 0.25, 0.75));
        scenario.token_placements.push(ScenarioTokenPlacement::new("tokens/skull.png", 0.5, 0.5));
        let (mut card, mut token, mut zone) = (Some(0), None, None);
        let mut harness = crate::app::harness::UiHarness::new();
        let mut draw = |harness: &mut crate::app::harness::UiHarness,
                        card: &mut Option<usize>,
                        token: &mut Option<usize>,
                        zone: &mut Option<String>| {
            harness.frame(|frame| {
                let mut selection = PlacementSelection { card, token, zone };
                draw_placement_inspector(
                    frame,
                    &mut scenario,
                    &game,
                    &mut selection,
                    "inspect",
                    0.0,
                    0.0,
                    INSPECTOR_WIDTH,
                    600.0,
                );
            });
        };
        draw(&mut harness, &mut card, &mut token, &mut zone);
        assert!(harness.region_center("inspect:x").is_some(), "the picked card's X field is drawn");

        // Clicking the token's row picks it instead of the card.
        let (row_x, row_y) = harness.region_center("inspect:token:0").expect("the token row is drawn");
        harness.move_mouse(row_x, row_y);
        draw(&mut harness, &mut card, &mut token, &mut zone);
        harness.press(row_x, row_y, 1, 1);
        draw(&mut harness, &mut card, &mut token, &mut zone);
        harness.release(row_x, row_y, 1);
        draw(&mut harness, &mut card, &mut token, &mut zone);
        assert_eq!((card, token), (None, Some(0)));
    }

    #[test]
    fn whole_numbers_show_without_a_decimal_point() {
        assert_eq!(number_text(50.0), "50");
        assert_eq!(number_text(12.5), "12.5");
    }
}
