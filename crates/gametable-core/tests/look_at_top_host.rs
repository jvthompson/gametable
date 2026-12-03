//! Looking at the top cards of a zone (a GameTable addition): a zone search limited to the cards
//! on top when it began, logged, and kept in the table state so others see the eye badge.

mod common;

use common::*;
use gametable_core::host_engine::{HostEngine, HostTransport};
use gametable_core::json::{self, JsonValue};
use gametable_core::models::{ActiveSearch, CardDefinition, GameDefinition, PlayerInfo, ZoneDefinition};
use gametable_core::session::{Session, SessionEnvironment};

struct SilentTransport {
    roster: Vec<PlayerInfo>,
}

impl HostTransport for SilentTransport {
    fn roster(&self) -> Vec<PlayerInfo> {
        self.roster.clone()
    }
    fn send_to(&mut self, _player_id: &str, _message_type: &str, _payload: JsonValue) {}
    fn broadcast(&mut self, _message_type: &str, _payload: JsonValue, _except_player_id: Option<&str>) {}
}

/// A shared deck of five cards, `c1` (bottom) to `c5` (top).
fn table() -> (HostEngine, SilentTransport) {
    let players = vec![host("ann", "Ann"), player("bob", "Bob")];
    let mut deck = ZoneDefinition::new("deck", "Deck");
    deck.shared = true;
    let mut game = GameDefinition::new("g1", "Game").with_cards(vec![CardDefinition::new("def", "Card")]);
    game.zones.push(deck);
    let cards = (1..=5).map(|index| card(&format!("c{index}")).in_zone("deck").z(index).build()).collect();
    let session = Session::new(game, "ann", state(players.clone(), cards), false, SessionEnvironment::system());
    (HostEngine::new(session, "ann", None), SilentTransport { roster: players })
}

fn send(engine: &mut HostEngine, transport: &mut SilentTransport, from: &str, message_type: &str, payload: &str) {
    engine.handle_message(from, message_type, &json::decode(payload).unwrap(), transport);
}

#[test]
fn a_look_keeps_the_cards_that_were_on_top_and_is_logged() {
    let (mut engine, mut transport) = table();
    send(&mut engine, &mut transport, "bob", "requestLookAtTopOfZone", r#"{"zoneId":"deck","count":3}"#);
    let searches = &engine.session.state().searches;
    assert_eq!(searches.len(), 1);
    assert_eq!(searches[0].searcher_id, "bob");
    assert_eq!(searches[0].looked_at_instance_ids, ["c5", "c4", "c3"]);
    let log: Vec<&str> = engine.session.state().log.iter().map(|entry| entry.message.as_str()).collect();
    assert_eq!(log, ["Bob looked at the top 3 cards of the Deck."]);

    send(&mut engine, &mut transport, "bob", "requestStopSearch", "{}");
    assert!(engine.session.state().searches.is_empty());
    assert_eq!(engine.session.state().log.last().unwrap().message, "Bob finished looking at the top cards.");
}

#[test]
fn a_look_takes_no_more_than_the_zone_holds_and_nothing_from_an_empty_count() {
    let (mut engine, mut transport) = table();
    send(&mut engine, &mut transport, "bob", "requestLookAtTopOfZone", r#"{"zoneId":"deck","count":0}"#);
    assert!(engine.session.state().searches.is_empty());
    send(&mut engine, &mut transport, "bob", "requestLookAtTopOfZone", r#"{"zoneId":"deck","count":1}"#);
    assert_eq!(engine.session.state().log.last().unwrap().message, "Bob looked at the top card of the Deck.");
    send(&mut engine, &mut transport, "bob", "requestLookAtTopOfZone", r#"{"zoneId":"deck","count":99}"#);
    assert_eq!(engine.session.state().searches[0].looked_at_instance_ids.len(), 5);
}

#[test]
fn the_looked_at_cards_survive_a_save_and_are_left_out_of_a_plain_search() {
    let look = ActiveSearch {
        looked_at_instance_ids: vec!["c5".into(), "c4".into()],
        ..ActiveSearch::from_json(
            &json::decode(r#"{"searcherId":"bob","targetType":"zone","targetId":"deck"}"#).unwrap(),
        )
        .unwrap()
    };
    assert_eq!(ActiveSearch::from_json(&look.to_json()).unwrap(), look);
    let plain = ActiveSearch { looked_at_instance_ids: Vec::new(), ..look };
    assert!(plain.to_json().get("lookedAtInstanceIds").is_none(), "older clients see an ordinary search");
}
