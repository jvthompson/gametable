//! The docked Chat / Log / Library panel: the C and L keys, the tabs, and the handle that shows and
//! hides it. Uses the bundled Standard 52-Card Deck in a practice game.

use std::collections::HashMap;

use gametable::app::harness::UiHarness;
use gametable::data::game_loader::load_standard_deck;
use gametable::table::{PracticeBackend, TableOptions, TableScreen};
use gametable_core::models::{CardZone, PlayerInfo, PlayerRole};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

/// Shared sidebar slots at 1280×720: two zones centred vertically in a 110-wide column.
const DECK: (f32, f32) = (55.0, 284.0);

fn practice_table() -> TableScreen {
    let players = vec![
        PlayerInfo::new("seat1", "Ann", PlayerRole::Host, 0xFF45_5A64),
        PlayerInfo::new("seat2", "Player 2", PlayerRole::Host, 0xFFE9_1E63),
    ];
    let empty = HashMap::new();
    let options = DealOptions {
        game: load_standard_deck(),
        players,
        local_player_id: "seat1".to_string(),
        deck_configs_by_player_id: Some(&empty),
        shared_deck_configs_by_zone_id: None,
        is_local_practice: true,
    };
    let session = Session::deal_from_zones(options, SessionEnvironment::system());
    TableScreen::new(TableOptions {
        backend: Box::new(PracticeBackend { session }),
        is_mirrored: false,
        local_avatar_path: None,
        avatar_keys: HashMap::new(),
        leave_button_label: "Leave Game".to_string(),
        leave_confirmation_message: "Leave?".to_string(),
        can_save_game: false,
        can_kick_players: false,
        can_load_scenario: true,
        collection_mode: false,
        spectator: false,
        deck_store: None,
    })
}

fn frame(harness: &mut UiHarness, table: &mut TableScreen) {
    harness.frame(|frame| {
        table.update(frame, 1.0 / 60.0);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
}

fn key(harness: &mut UiHarness, table: &mut TableScreen, key: &'static str) {
    harness.frame(|frame| {
        table.update(frame, 1.0 / 60.0);
        table.key_pressed(frame, key, false);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
}

fn hover(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32)) {
    harness.move_mouse(at.0, at.1);
    frame(harness, table);
    frame(harness, table);
}

fn settle(harness: &mut UiHarness, table: &mut TableScreen) {
    for _ in 0..40 {
        frame(harness, table);
    }
}

fn click(harness: &mut UiHarness, table: &mut TableScreen, region_id: &str) {
    settle(harness, table);
    harness.click_region(region_id, &mut |frame| {
        table.update(frame, 1.0 / 60.0);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
}

#[test]
fn c_and_l_open_the_dock_on_their_tab_and_close_it_again() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    assert!(!table.is_dock_open());

    key(&mut harness, &mut table, "c");
    assert!(table.is_dock_open());
    assert_eq!(table.dock_tab_label(), "Chat");
    assert!(table.is_chat_open());

    // L while Chat shows switches tabs rather than closing.
    key(&mut harness, &mut table, "l");
    assert!(table.is_dock_open());
    assert_eq!(table.dock_tab_label(), "Log");

    // L on the Log tab hides it; C brings it back on Chat.
    key(&mut harness, &mut table, "l");
    assert!(!table.is_dock_open());
    key(&mut harness, &mut table, "c");
    assert_eq!(table.dock_tab_label(), "Chat");
}

#[test]
fn the_tabs_switch_and_the_handle_hides_and_shows_the_dock() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    key(&mut harness, &mut table, "c");

    click(&mut harness, &mut table, "dock:tab:library");
    assert_eq!(table.dock_tab_label(), "Library");
    click(&mut harness, &mut table, "dock:tab:log");
    assert_eq!(table.dock_tab_label(), "Log");

    // The handle hides the panel; with it hidden the handle sits on the screen's edge and shows it again
    // on the tab it had.
    click(&mut harness, &mut table, "dock:handle");
    assert!(!table.is_dock_open());
    click(&mut harness, &mut table, "dock:handle");
    assert!(table.is_dock_open());
    assert_eq!(table.dock_tab_label(), "Log");
}

#[test]
fn the_table_is_squeezed_by_the_open_dock_and_restored_when_it_hides() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    settle(&mut harness, &mut table);
    let full_width = table.table_width();
    key(&mut harness, &mut table, "c");
    settle(&mut harness, &mut table);
    assert!(table.table_width() < full_width - 300.0, "the dock takes room from the table");
    key(&mut harness, &mut table, "c");
    settle(&mut harness, &mut table);
    assert!((table.table_width() - full_width).abs() < 1.0, "hiding it gives the room back");
}

#[test]
fn a_card_dragged_from_the_library_tab_lands_on_the_table() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    key(&mut harness, &mut table, "c");
    click(&mut harness, &mut table, "dock:tab:library");
    settle(&mut harness, &mut table);

    let card_id = gametable::data::game_loader::load_standard_deck().cards()[0].id.clone();
    let (from_x, from_y) = harness.region_center(&format!("lib:{card_id}")).expect("the library tile is drawn");
    let to = (400.0, 300.0);
    harness.move_mouse(from_x, from_y);
    frame(&mut harness, &mut table);
    harness.press(from_x, from_y, 1, 1);
    frame(&mut harness, &mut table);
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        harness.move_mouse(from_x + (to.0 - from_x) * t, from_y + (to.1 - from_y) * t);
        frame(&mut harness, &mut table);
    }
    harness.release(to.0, to.1, 1);
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);

    let on_table = table
        .backend()
        .session()
        .state()
        .cards()
        .iter()
        .filter(|card| card.zone == CardZone::Table && card.definition_id == card_id)
        .count();
    assert_eq!(on_table, 1, "a copy of the library card was put on the table");
}
