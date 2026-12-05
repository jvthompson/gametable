//! Tokens typed `|CardToken` (a GameTable addition): recognised by their type in any letter case,
//! and placed from a token bag as a card token owned by whoever placed it, instead of a round
//! image token.

mod common;

use common::*;
use gametable_core::json;
use gametable_core::models::{
    BoardWidgetInstance, BoardWidgetKind, GameDefinition, RevealedToken, TokenDefinition, WidgetSizeOverride,
};
use gametable_core::session::{Session, SessionEnvironment};
use gametable_core::table_actions::convert_image_token_to_card_token;

fn token(name: &str, image_path: &str) -> TokenDefinition {
    TokenDefinition { id: image_path.to_string(), name: name.to_string(), image_path: Some(image_path.to_string()) }
}

/// A game with an Experience card token and a round Clue token.
fn game_with_tokens() -> GameDefinition {
    let mut game =
        GameDefinition::from_json(&json::decode(r#"{"id":"g","name":"G","cards":[]}"#).unwrap()).unwrap();
    game.tokens = vec![token("Experience|CardToken", "experience.png"), token("Clue|Chaos", "clue.png")];
    game
}

#[test]
fn the_card_token_type_is_recognised_in_any_letter_case() {
    assert!(token("Experience|CardToken", "a.png").is_card_token());
    assert!(token("Experience | cardtoken ", "a.png").is_card_token());
    assert!(!token("Clue|Chaos", "a.png").is_card_token());
    assert!(!token("Experience", "a.png").is_card_token());
    let game = game_with_tokens();
    assert!(game.is_card_token_image("experience.png"));
    assert!(!game.is_card_token_image("clue.png"));
    assert!(!game.is_card_token_image("unknown.png"));
}

#[test]
fn converting_an_image_token_makes_an_owned_card_token_on_top_of_the_card_layer() {
    let mut image_token = BoardWidgetInstance::new("t", BoardWidgetKind::ImageToken, 0.5, 0.5, 40);
    image_token.image_path = Some("experience.png".to_string());
    image_token.size_override = Some(WidgetSizeOverride::NativeImageSize);
    let cards = vec![card("c1").z(3).build(), card("c2").z(7).build()];
    let original = state(vec![player("a", "Ann")], cards).with_widgets(vec![image_token]);

    let converted = convert_image_token_to_card_token(&original, "t", "a");
    let widget = converted.widget_by_id("t").unwrap();
    assert_eq!(widget.kind, BoardWidgetKind::CardToken);
    assert_eq!(widget.owner_id.as_deref(), Some("a"));
    assert_eq!(widget.size_override, None);
    assert_eq!(widget.z_index, 8, "above the highest card");
    assert_eq!(widget.image_path.as_deref(), Some("experience.png"), "keeps its image");

    // Anything but an image token is left alone.
    assert_eq!(convert_image_token_to_card_token(&converted, "t", "a"), converted);
    assert_eq!(convert_image_token_to_card_token(&original, "missing", "a"), original);
}

/// A session whose bag has revealed the Experience card token (slot 1) and a Clue (slot 2).
fn session_with_revealed_tokens() -> Session {
    let mut bag = BoardWidgetInstance::new("bag", BoardWidgetKind::TokenBag, 0.5, 0.5, 0);
    bag.bag_revealed =
        vec![RevealedToken::new("slot1", "experience.png"), RevealedToken::new("slot2", "clue.png")];
    let table = state(vec![player("a", "Ann")], Vec::new()).with_widgets(vec![bag]);
    Session::new(game_with_tokens(), "a", table, true, SessionEnvironment::system())
}

#[test]
fn a_card_token_drawn_from_a_bag_is_placed_as_a_card_token() {
    let mut session = session_with_revealed_tokens();
    session.place_bag_token_on_table("bag", "slot1", "placed", 0.3, 0.3, "a");
    let placed = session.state().widget_by_id("placed").unwrap();
    assert_eq!(placed.kind, BoardWidgetKind::CardToken);
    assert_eq!(placed.owner_id.as_deref(), Some("a"));
    assert_eq!(placed.image_path.as_deref(), Some("experience.png"));
}

#[test]
fn any_other_token_drawn_from_a_bag_stays_an_image_token() {
    let mut session = session_with_revealed_tokens();
    session.place_bag_token_on_table("bag", "slot2", "placed", 0.3, 0.3, "a");
    let placed = session.state().widget_by_id("placed").unwrap();
    assert_eq!(placed.kind, BoardWidgetKind::ImageToken);
    assert_eq!(placed.owner_id, None);
}
