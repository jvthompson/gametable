//! Temporary zones through real frames (a GameTable addition). The standard deck plus an owned
//! "Leader" zone dealt one card, docked in the local player's area at the bottom right. Drawing
//! that card out empties the zone: an ordinary zone stays and takes the card back when it is
//! dropped there, a Temporary one disappears and the same drop leaves the card in the hand.

use std::collections::HashMap;

use gametable::app::harness::UiHarness;
use gametable::data::game_loader::load_standard_deck;
use gametable::table::{PracticeBackend, TableOptions, TableScreen};
use gametable_core::models::{CardZone, DeckEntry, GameDefinition, PlayerInfo, PlayerRole, ZoneDefinition};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

/// The Leader zone's slot: the bottom row's only zone, just left of the avatar corner (the left
/// sidebar takes 110, the 110-wide slot and avatar sit at the right of the 140-high band).
const LEADER_ZONE: (f32, f32) = (1115.0, 650.0);
/// The middle of the local player's hand band (one card fanned at the centre).
const HAND_CARD: (f32, f32) = (695.0, 640.0);

fn game_with_a_leader_zone(temporary: bool) -> GameDefinition {
    let mut game = load_standard_deck();
    let leader_card_id = game.cards()[0].id.clone();
    game.zones.push(ZoneDefinition {
        temporary,
        entries: vec![DeckEntry::new(leader_card_id, 1)],
        ..ZoneDefinition::new("leader", "Leader")
    });
    game
}

fn practice_table(game: GameDefinition) -> TableScreen {
    let players = vec![
        PlayerInfo::new("seat1", "Ann", PlayerRole::Host, 0xFF45_5A64),
        PlayerInfo::new("seat2", "Player 2", PlayerRole::Host, 0xFFE9_1E63),
    ];
    let empty = HashMap::new();
    let options = DealOptions {
        game,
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

fn drag(harness: &mut UiHarness, table: &mut TableScreen, from: (f32, f32), to: (f32, f32)) {
    hover(harness, table, from);
    harness.press(from.0, from.1, 1, 1);
    frame(harness, table);
    for step in 1..=8 {
        let t = step as f32 / 8.0;
        harness.move_mouse(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        frame(harness, table);
    }
    harness.release(to.0, to.1, 1);
    frame(harness, table);
    frame(harness, table);
}

fn my_hand_count(table: &TableScreen) -> usize {
    let cards = table.backend().session().state().cards();
    cards.iter().filter(|card| card.zone == CardZone::Hand && card.owner_id.as_deref() == Some("seat1")).count()
}

fn my_leader_zone_count(table: &TableScreen) -> usize {
    let cards = table.backend().session().state().cards();
    cards
        .iter()
        .filter(|card| card.zone == CardZone::Zone && card.zone_id.as_deref() == Some("leader"))
        .filter(|card| card.owner_id.as_deref() == Some("seat1"))
        .count()
}

/// Draws the Leader card into the hand, then drags it back to where the Leader zone was.
fn empty_the_leader_zone_then_drop_its_card_back(temporary: bool) -> TableScreen {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_a_leader_zone(temporary));
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);
    assert_eq!(my_leader_zone_count(&table), 1, "the Leader zone is dealt its card");

    hover(&mut harness, &mut table, LEADER_ZONE);
    key(&mut harness, &mut table, "1");
    assert_eq!(my_hand_count(&table), 1, "drew the Leader card from its zone");
    assert_eq!(my_leader_zone_count(&table), 0);

    drag(&mut harness, &mut table, HAND_CARD, LEADER_ZONE);
    table
}

#[test]
fn an_emptied_ordinary_zone_stays_and_takes_its_card_back() {
    let table = empty_the_leader_zone_then_drop_its_card_back(false);
    assert_eq!(my_leader_zone_count(&table), 1);
    assert_eq!(my_hand_count(&table), 0);
}

#[test]
fn an_emptied_temporary_zone_disappears_and_takes_no_drops() {
    let table = empty_the_leader_zone_then_drop_its_card_back(true);
    assert_eq!(my_leader_zone_count(&table), 0, "the hidden zone can't be dropped on");
    assert_eq!(my_hand_count(&table), 1, "the card stays in the hand");
}
