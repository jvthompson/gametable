//! Undo in a practice game: Ctrl+Z and the Game Menu's Undo Last Action put the table back as it was
//! before the last change. Uses the bundled Standard 52-Card Deck.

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

fn cards_in(table: &TableScreen, zone: CardZone) -> usize {
    table.backend().session().state().cards().iter().filter(|card| card.zone == zone).count()
}

#[test]
fn ctrl_z_undoes_a_draw_in_a_practice_game() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);
    assert!(table.backend().supports_undo());
    assert!(!table.backend().can_undo(), "nothing to undo before the first action");

    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "1");
    assert_eq!(cards_in(&table, CardZone::Hand), 1);
    assert!(table.backend().can_undo());

    harness.hold("lctrl");
    key(&mut harness, &mut table, "z");
    harness.let_go("lctrl");
    assert_eq!(cards_in(&table, CardZone::Hand), 0, "the drawn card is back in the deck");
    assert_eq!(cards_in(&table, CardZone::Zone), 52);
    assert!(!table.backend().can_undo());

    // Undoing again with nothing left changes nothing and doesn't panic.
    harness.hold("lctrl");
    key(&mut harness, &mut table, "z");
    harness.let_go("lctrl");
    assert_eq!(cards_in(&table, CardZone::Zone), 52);
}

#[test]
fn several_actions_undo_one_at_a_time() {
    let mut harness = UiHarness::new();
    let mut table = practice_table();
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "1");
    hover(&mut harness, &mut table, DECK);
    key(&mut harness, &mut table, "2");
    assert_eq!(cards_in(&table, CardZone::Hand), 3, "one card, then two more");
    harness.hold("lctrl");
    key(&mut harness, &mut table, "z");
    harness.let_go("lctrl");
    assert_eq!(cards_in(&table, CardZone::Hand), 1, "only the last draw is undone");
}
