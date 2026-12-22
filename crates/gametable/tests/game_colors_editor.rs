//! The Game Definition Editor's game colours: the General tab's "Game Colors" list, and picking
//! one of them from a colour field's Game Colors button, through real frames.

use gametable::app::Frame;
use gametable::app::harness::UiHarness;
use gametable::screens::gamedef::EditorModel;
use gametable::screens::gamedef::common::StableKeys;
use gametable::screens::gamedef::settings_tab::{GeneralSection, SettingsTab};
use gametable_core::json::{decode, encode_indented};
use gametable_core::models::{GameColor, GameDefinition};

fn model() -> EditorModel {
    let game = GameDefinition::new("test", "Test Game");
    let card_keys = StableKeys::default();
    EditorModel { folder_path: std::env::temp_dir().to_string_lossy().into_owned(), game, card_keys }
}

fn game_color(name: &str, color_hex: &str) -> GameColor {
    GameColor { name: name.into(), color_hex: color_hex.into() }
}

#[test]
fn the_general_tab_adds_and_deletes_game_colors() {
    let mut harness = UiHarness::new();
    let mut model = model();
    let mut tab = SettingsTab::default();
    {
        let mut draw =
            |frame: &mut Frame| tab.draw(frame, &mut model, GeneralSection::Colors, 0.0, 40.0, 1280.0, 680.0);
        harness.click_region("gs:addgamecolor", &mut draw);
        harness.click_region("gs:addgamecolor", &mut draw);
    }
    assert_eq!(model.game.game_colors.len(), 2);
    assert!(model.game.game_colors.iter().all(|color| color.color_hex == "#808080"));

    let delete_region = {
        let mut draw =
            |frame: &mut Frame| tab.draw(frame, &mut model, GeneralSection::Colors, 0.0, 40.0, 1280.0, 680.0);
        harness.frame(|frame| draw(frame));
        let regions = harness.ui.recorded_regions.as_ref().unwrap();
        let mut deletes: Vec<&String> =
            regions.keys().filter(|id| id.starts_with("gs:gamecolor:") && id.ends_with(":del")).collect();
        deletes.sort();
        deletes[0].clone()
    };
    {
        let mut draw =
            |frame: &mut Frame| tab.draw(frame, &mut model, GeneralSection::Colors, 0.0, 40.0, 1280.0, 680.0);
        harness.click_region(&delete_region, &mut draw);
    }
    assert_eq!(model.game.game_colors.len(), 1);
}

#[test]
fn a_table_color_can_be_picked_from_the_game_colors() {
    let mut harness = UiHarness::new();
    let mut model = model();
    model.game.game_colors = vec![game_color("Red", "#D32F2F"), game_color("Forest", "#2E7D32")];
    let mut tab = SettingsTab::default();
    {
        // Scrolled so the Table Colors section is in view.
        let mut draw =
            |frame: &mut Frame| tab.draw(frame, &mut model, GeneralSection::Colors, 0.0, -300.0, 1280.0, 1000.0);
        harness.click_region(&Frame::game_color_button_id("gs:tableColor"), &mut draw);
        harness.frame(|frame| draw(frame));
        harness.click_region(&Frame::game_color_row_id("gs:tableColor", 1), &mut draw);
    }
    assert_eq!(model.game.table_color.as_deref(), Some("#2E7D32"));
}

#[test]
fn plain_color_fields_have_no_game_colors_button() {
    let mut harness = UiHarness::new();
    let mut color = 0xFF11_2233;
    harness.frame(|frame| {
        (color, _) = frame.color_field("plain", 20.0, 20.0, 240.0, color, None, None);
    });
    let regions = harness.ui.recorded_regions.as_ref().unwrap();
    assert!(regions.contains_key("plain:full"));
    assert!(!regions.contains_key(&Frame::game_color_button_id("plain")));
}

#[test]
fn game_colors_round_trip_through_json_and_are_left_out_when_empty() {
    let mut game = GameDefinition::new("test", "Test Game");
    let without_colors = game.to_json();
    assert!(without_colors.get("gameColors").is_none());

    game.game_colors = vec![game_color("Amber", "#FFC107")];
    let text = encode_indented(&game.to_json()).unwrap();
    let read_back = GameDefinition::from_json(&decode(&text).unwrap()).unwrap();
    assert_eq!(read_back.game_colors, game.game_colors);
}
