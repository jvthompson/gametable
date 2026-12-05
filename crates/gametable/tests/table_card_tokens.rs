//! Card tokens made from a token typed `|CardToken`, through real frames (a GameTable addition).
//! The standard deck with an "Experience|CardToken" token (its image missing, so it draws as a
//! plain card). Dragged from the token picker it lands on the table as a card token owned by the
//! player; Space previews it, for its owner and for other players alike; F flips it, Q and E turn
//! it a quarter, and X deletes it. Other players can only look.

use std::collections::HashMap;

use gametable::app::harness::UiHarness;
use gametable::data::game_loader::load_standard_deck;
use gametable::table::{PracticeBackend, TableOptions, TableScreen};
use gametable_core::models::{
    BoardWidgetInstance, BoardWidgetKind, GameDefinition, PlayerInfo, PlayerRole, TokenDefinition,
};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

/// The middle of the table with only the left sidebar showing.
const TABLE_MIDDLE: (f32, f32) = (695.0, 360.0);
/// An empty spot of the table, away from the middle.
const EMPTY_TABLE: (f32, f32) = (400.0, 250.0);
/// The middle of the local player's hand band.
const HAND: (f32, f32) = (695.0, 650.0);
/// The deck in the left sidebar (with the discard pile below it).
const DECK: (f32, f32) = (55.0, 284.0);
const EXPERIENCE_IMAGE: &str = "experience.png";

fn game_with_an_experience_card_token() -> GameDefinition {
    let mut game = load_standard_deck();
    // The image doesn't exist; the folder only lets the token's image path resolve.
    game.folder_path = Some(std::env::temp_dir().join("gametable-card-token-test").to_string_lossy().into_owned());
    game.uses_tokens = true;
    game.tokens.push(TokenDefinition {
        id: "experience".to_string(),
        name: "Experience|CardToken".to_string(),
        image_path: Some(EXPERIENCE_IMAGE.to_string()),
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

fn card_tokens(table: &TableScreen) -> Vec<BoardWidgetInstance> {
    let widgets = table.backend().session().state().widgets();
    widgets.iter().filter(|widget| widget.kind == BoardWidgetKind::CardToken).cloned().collect()
}

/// The only card token on the table.
fn the_card_token(table: &TableScreen) -> BoardWidgetInstance {
    let tokens = card_tokens(table);
    assert_eq!(tokens.len(), 1, "{tokens:?}");
    tokens[0].clone()
}

#[test]
fn a_card_token_from_the_picker_previews_flips_turns_and_is_deleted_with_x() {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_an_experience_card_token());
    table.apply_development_setup("tokens");
    frame(&mut harness, &mut table);
    frame(&mut harness, &mut table);

    // Dragged from the picker onto the table, it is a card token with the token's image, mine.
    let tile = harness.region_center(&format!("tokenPicker:{EXPERIENCE_IMAGE}")).expect("the picker shows it");
    drag(&mut harness, &mut table, tile, TABLE_MIDDLE);
    let token = the_card_token(&table);
    assert_eq!(token.image_path.as_deref(), Some(EXPERIENCE_IMAGE));
    assert_eq!(token.owner_id.as_deref(), Some("seat1"));
    assert!(token.face_up);

    // With the picker closed, hovering it means Space would preview it.
    harness.click_region("tokenPicker:close", &mut |frame| {
        table.update(frame, 1.0 / 60.0);
        table.draw(frame, 0.0, 0.0, 1280.0, 720.0);
    });
    hover(&mut harness, &mut table, EMPTY_TABLE);
    assert_eq!(table.hovered_image_card_token_instance_id(), None);
    hover(&mut harness, &mut table, TABLE_MIDDLE);
    assert_eq!(table.hovered_image_card_token_instance_id(), Some(token.instance_id.clone()));

    // F flips it face down (it shows the default card back) and back up.
    key(&mut harness, &mut table, "f");
    assert!(!the_card_token(&table).face_up, "flipped face down");
    key(&mut harness, &mut table, "f");
    assert!(the_card_token(&table).face_up, "flipped face up again");

    // E turns it a quarter clockwise, Q back.
    key(&mut harness, &mut table, "e");
    assert_eq!(the_card_token(&table).rotation_turns, 1.0);
    key(&mut harness, &mut table, "q");
    assert_eq!(the_card_token(&table).rotation_turns, 0.0);

    // It can't go into a hand or a deck: dropped on either, it stays where it was on the table.
    let before = the_card_token(&table);
    drag(&mut harness, &mut table, TABLE_MIDDLE, HAND);
    drag(&mut harness, &mut table, TABLE_MIDDLE, DECK);
    let after = the_card_token(&table);
    assert_eq!((after.x, after.y, after.zone_id.clone()), (before.x, before.y, None), "{after:?}");
    hover(&mut harness, &mut table, TABLE_MIDDLE);

    // X deletes it.
    key(&mut harness, &mut table, "x");
    assert!(card_tokens(&table).is_empty(), "deleted");
}

#[test]
fn another_players_card_token_can_be_previewed_but_not_flipped_or_deleted() {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_an_experience_card_token());
    table.backend_mut().session_mut().create_widget(
        "theirs",
        BoardWidgetKind::CardToken,
        0.5,
        0.5,
        "seat2",
        Some(EXPERIENCE_IMAGE),
    );
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, TABLE_MIDDLE);
    assert_eq!(table.hovered_image_card_token_instance_id().as_deref(), Some("theirs"));

    key(&mut harness, &mut table, "f");
    key(&mut harness, &mut table, "x");
    let token = the_card_token(&table);
    assert!(token.face_up, "not mine to flip");
    assert_eq!(token.owner_id.as_deref(), Some("seat2"));
}

#[test]
fn the_plain_card_token_is_not_previewed() {
    let mut harness = UiHarness::new();
    let mut table = practice_table(game_with_an_experience_card_token());
    table.backend_mut().session_mut().create_widget("plain", BoardWidgetKind::CardToken, 0.5, 0.5, "seat1", None);
    frame(&mut harness, &mut table);
    hover(&mut harness, &mut table, TABLE_MIDDLE);
    assert_eq!(table.hovered_image_card_token_instance_id(), None);
    key(&mut harness, &mut table, "x");
    assert!(card_tokens(&table).is_empty(), "X still deletes it");
}
