//! The Space preview of another player's cards, through real frames. The standard deck plus an
//! owned "Leader" zone dealt one card to each player. A face-up card on top of the other player's
//! Leader zone can be previewed, whether that zone sits on their playmat or is docked in their
//! player area; a face-down one stays hidden. A loose card of theirs on the table can always be
//! previewed.

use std::collections::HashMap;

use gametable::app::harness::UiHarness;
use gametable::data::game_loader::load_standard_deck;
use gametable::table::{PracticeBackend, TableOptions, TableScreen};
use gametable_core::models::{
    BoardPlayerPlacement, BoardZonePlacement, CardInstance, CardZone, DeckEntry, GameBoardDefinition,
    GameDefinition, PlayerInfo, PlayerRole, ZoneDefinition,
};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

/// The middle of the table (and of a board placed there) with only the left sidebar showing.
const TABLE_MIDDLE: (f32, f32) = (695.0, 360.0);
/// The other player's docked Leader zone: in the top band, straight above the local one at (1115, 650).
const THEIR_DOCKED_LEADER_ZONE: (f32, f32) = (1115.0, 70.0);
/// An empty spot of the table, away from every zone.
const EMPTY_TABLE: (f32, f32) = (900.0, 300.0);

/// The standard deck with an owned, face-up "Leader" zone dealt one card. With
/// `on_their_playmat`, the second player's board sits in the middle of the table with the
/// Leader zone in its middle.
fn game_with_a_leader_zone(on_their_playmat: bool) -> GameDefinition {
    let mut game = load_standard_deck();
    for card in game.cards_mut() {
        card.unownable = false;
    }
    let leader_card_id = game.cards()[0].id.clone();
    game.zones.push(ZoneDefinition {
        face_up: true,
        entries: vec![DeckEntry::new(leader_card_id, 1)],
        ..ZoneDefinition::new("leader", "Leader")
    });
    if on_their_playmat {
        let mut board = GameBoardDefinition {
            player_placements: vec![BoardPlayerPlacement::new(2, 1280.0, 720.0)],
            ..GameBoardDefinition::new("missing-image.png")
        };
        board.zone_placements.push(BoardZonePlacement::new("leader", 0.5, 0.5));
        game.game_boards.push(board);
    }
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

/// The table with the seeding done, as when it is first shown.
fn entered(harness: &mut UiHarness, table: &mut TableScreen) {
    harness.frame(|frame| table.enter(frame));
    frame(harness, table);
    frame(harness, table);
}

fn hover(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32)) {
    harness.move_mouse(at.0, at.1);
    frame(harness, table);
    frame(harness, table);
}

/// The card dealt into the second player's Leader zone.
fn their_leader_card(table: &TableScreen) -> CardInstance {
    let state = table.backend().session().state();
    state
        .cards()
        .iter()
        .find(|card| card.zone_id.as_deref() == Some("leader") && card.owner_id.as_deref() == Some("seat2"))
        .cloned()
        .expect("the other player has a Leader card")
}

/// Hovering their Leader zone at `at` previews its card while face up, and nothing once face down.
fn previews_their_leader_card_only_face_up(harness: &mut UiHarness, table: &mut TableScreen, at: (f32, f32)) {
    let leader = their_leader_card(table);
    assert!(leader.face_up, "dealt face up: {leader:?}");
    hover(harness, table, at);
    assert_eq!(table.hovered_card_instance_id(), Some(leader.instance_id.as_str()), "face up: previewed");

    table.backend_mut().session_mut().flip_card(&leader.instance_id, "seat2").unwrap();
    hover(harness, table, EMPTY_TABLE);
    hover(harness, table, at);
    assert_eq!(table.hovered_card_instance_id(), None, "face down: stays hidden");
}

#[test]
fn a_face_up_card_in_their_zone_on_their_playmat_can_be_previewed() {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_a_leader_zone(true));
    entered(&mut harness, &mut table);
    previews_their_leader_card_only_face_up(&mut harness, &mut table, TABLE_MIDDLE);
}

#[test]
fn a_face_up_card_in_their_docked_zone_can_be_previewed() {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_a_leader_zone(false));
    entered(&mut harness, &mut table);
    previews_their_leader_card_only_face_up(&mut harness, &mut table, THEIR_DOCKED_LEADER_ZONE);
}

#[test]
fn their_loose_card_on_their_playmat_can_be_previewed() {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_a_leader_zone(true));
    // One of their deck cards lies on their board, left of its middle, face down.
    let deck_card = table
        .backend()
        .session()
        .state()
        .cards()
        .iter()
        .find(|card| card.zone == CardZone::Zone && card.zone_id.as_deref() != Some("leader"))
        .cloned()
        .unwrap();
    let session = table.backend_mut().session_mut();
    session.move_card(&deck_card.instance_id, 0.4, 0.5, "seat1").unwrap();
    session.give_card(&deck_card.instance_id, Some("seat2"), "seat1").unwrap();
    entered(&mut harness, &mut table);
    let loose_card = table.backend().session().state().card_by_id(&deck_card.instance_id).unwrap().clone();
    assert_eq!(loose_card.zone, CardZone::Table);
    let (_, card_x, card_y) =
        table.hit_item_centers().into_iter().find(|(kind, _, _)| *kind == "tableCard").expect("drawn on the table");
    hover(&mut harness, &mut table, (card_x, card_y));
    assert_eq!(table.hovered_card_instance_id(), Some(deck_card.instance_id.as_str()));
}
