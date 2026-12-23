//! A server room names its game in `gameData` (clients already downloaded it); a client without that copy asks
//! with `requestGameData` and is sent the whole game.

mod common;

use common::*;
use gametable_core::host_engine::{HostEngine, HostTransport};
use gametable_core::json::JsonValue;
use gametable_core::models::{CardDefinition, GameDefinition, PlayerInfo};
use gametable_core::session::{Session, SessionEnvironment};

struct RecordingTransport {
    roster: Vec<PlayerInfo>,
    sent: Vec<(String, String, JsonValue)>,
}

impl HostTransport for RecordingTransport {
    fn roster(&self) -> Vec<PlayerInfo> {
        self.roster.clone()
    }
    fn send_to(&mut self, player_id: &str, message_type: &str, payload: JsonValue) {
        self.sent.push((player_id.to_string(), message_type.to_string(), payload));
    }
    fn broadcast(&mut self, _message_type: &str, _payload: JsonValue, _except_player_id: Option<&str>) {}
}

fn engine() -> (HostEngine, RecordingTransport) {
    let players = vec![host("ann", "Ann"), player("bob", "Bob")];
    let game = GameDefinition::new("g1", "Game").with_cards(vec![CardDefinition::new("luke", "Luke Skywalker")]);
    let session = Session::new(game, "ann", state(players.clone(), Vec::new()), false, SessionEnvironment::system());
    (HostEngine::new(session, "ann", None), RecordingTransport { roster: players, sent: Vec::new() })
}

#[test]
fn a_game_sent_by_reference_names_the_game_and_its_version() {
    let (mut engine, _) = engine();
    assert!(engine.game_data_payload().get("cards").is_some(), "by default the whole game goes out");
    engine.send_game_data_by_reference("hash123");
    let payload = engine.game_data_payload();
    let reference = payload.get("gameRef").expect("a reference");
    assert_eq!(reference.get("id").and_then(JsonValue::as_str), Some("g1"));
    assert_eq!(reference.get("manifestHash").and_then(JsonValue::as_str), Some("hash123"));
    assert!(payload.get("cards").is_none(), "no cards in a reference");
}

#[test]
fn a_player_who_joins_gets_the_reference_and_can_ask_for_the_whole_game() {
    let (mut engine, mut transport) = engine();
    engine.send_game_data_by_reference("hash123");
    let roster = transport.roster();
    engine.on_roster(&roster, &mut transport);
    let sent: Vec<_> = transport.sent.iter().filter(|(_, kind, _)| kind == "gameData").collect();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].2.get("gameRef").is_some());

    transport.sent.clear();
    engine.handle_message("bob", "requestGameData", &JsonValue::Object(Default::default()), &mut transport);
    let whole: Vec<_> = transport.sent.iter().filter(|(to, kind, _)| to == "bob" && kind == "gameData").collect();
    assert_eq!(whole.len(), 1, "only the one who asked is sent the game");
    assert!(whole[0].2.get("cards").is_some() && whole[0].2.get("gameRef").is_none());
}
