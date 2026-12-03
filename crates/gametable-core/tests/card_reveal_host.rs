//! Revealing a card from hand (a GameTable addition): the host checks the card is in the
//! revealer's hand, logs it (naming the card only when everyone saw it) and sends `cardRevealed`
//! only to the players it was shown to.

mod common;

use common::*;
use gametable_core::host_engine::{HostEngine, HostTransport};
use gametable_core::json::{self, JsonValue};
use gametable_core::models::{CardDefinition, GameDefinition, PlayerInfo};
use gametable_core::session::{Session, SessionEnvironment};

/// What the host sent: (recipient, or `None` for a broadcast; message type; who a broadcast skipped).
type SentMessage = (Option<String>, String, Option<String>);

struct RecordingTransport {
    roster: Vec<PlayerInfo>,
    sent: Vec<SentMessage>,
}

impl HostTransport for RecordingTransport {
    fn roster(&self) -> Vec<PlayerInfo> {
        self.roster.clone()
    }
    fn send_to(&mut self, player_id: &str, message_type: &str, _payload: JsonValue) {
        self.sent.push((Some(player_id.to_string()), message_type.to_string(), None));
    }
    fn broadcast(&mut self, message_type: &str, _payload: JsonValue, except_player_id: Option<&str>) {
        self.sent.push((None, message_type.to_string(), except_player_id.map(str::to_string)));
    }
}

impl RecordingTransport {
    fn reveals(&self) -> Vec<SentMessage> {
        self.sent.iter().filter(|(_, message_type, _)| message_type == "cardRevealed").cloned().collect()
    }
}

/// Ann hosts at her own table; Bob has Luke Skywalker in hand and a card on the table; Cy watches.
fn table() -> (HostEngine, RecordingTransport) {
    let players = vec![host("ann", "Ann"), player("bob", "Bob"), player("cy", "Cy")];
    let game = GameDefinition::new("g1", "Game").with_cards(vec![CardDefinition::new("luke", "Luke Skywalker")]);
    let cards = vec![
        card("in-hand").definition("luke").in_hand("bob").build(),
        card("on-table").definition("luke").owner("bob").face_up().build(),
    ];
    let session = Session::new(game, "ann", state(players.clone(), cards), false, SessionEnvironment::system());
    (HostEngine::new(session, "ann", None), RecordingTransport { roster: players, sent: Vec::new() })
}

fn reveal(engine: &mut HostEngine, transport: &mut RecordingTransport, from: &str, payload: &str) {
    engine.handle_message(from, "requestRevealCardFromHand", &json::decode(payload).unwrap(), transport);
}

fn log_messages(engine: &HostEngine) -> Vec<String> {
    engine.session.state().log.iter().map(|entry| entry.message.clone()).collect()
}

#[test]
fn a_card_shown_to_everyone_goes_to_all_but_the_revealer_and_is_named_in_the_log() {
    let (mut engine, mut transport) = table();
    let revision_before = engine.session.state().revision;
    reveal(&mut engine, &mut transport, "bob", r#"{"instanceId":"in-hand"}"#);

    assert_eq!(transport.reveals(), [(None, "cardRevealed".to_string(), Some("bob".to_string()))]);
    let shown_to_host = engine.session.take_card_reveals_to_show();
    assert_eq!(shown_to_host.len(), 1, "the hosting player sees it too");
    assert_eq!(shown_to_host[0].definition_id, "luke");
    assert_eq!(shown_to_host[0].heading(), "Bob revealed card from hand.");
    assert_eq!(log_messages(&engine), ["Bob revealed Luke Skywalker from hand."]);
    assert!(engine.session.state().revision > revision_before, "the log entry reaches the players");
}

#[test]
fn a_card_shown_to_one_player_goes_only_to_them_and_the_log_keeps_it_secret() {
    let (mut engine, mut transport) = table();
    reveal(&mut engine, &mut transport, "bob", r#"{"instanceId":"in-hand","toPlayerId":"cy"}"#);

    assert_eq!(transport.reveals(), [(Some("cy".to_string()), "cardRevealed".to_string(), None)]);
    assert!(engine.session.take_card_reveals_to_show().is_empty(), "the host wasn't shown it");
    assert_eq!(log_messages(&engine), ["Bob revealed a card from hand to Cy."]);
}

#[test]
fn a_card_shown_to_the_hosting_player_shows_on_their_table() {
    let (mut engine, mut transport) = table();
    reveal(&mut engine, &mut transport, "bob", r#"{"instanceId":"in-hand","toPlayerId":"ann"}"#);

    assert!(transport.reveals().is_empty());
    assert_eq!(engine.session.take_card_reveals_to_show().len(), 1);
}

#[test]
fn only_the_owner_can_reveal_and_only_from_hand() {
    let (mut engine, mut transport) = table();
    reveal(&mut engine, &mut transport, "cy", r#"{"instanceId":"in-hand"}"#);
    reveal(&mut engine, &mut transport, "bob", r#"{"instanceId":"on-table"}"#);
    reveal(&mut engine, &mut transport, "bob", r#"{"instanceId":"in-hand","toPlayerId":"bob"}"#);
    reveal(&mut engine, &mut transport, "bob", r#"{"instanceId":"in-hand","toPlayerId":"nobody"}"#);

    assert!(transport.reveals().is_empty());
    assert!(engine.session.take_card_reveals_to_show().is_empty());
    assert!(log_messages(&engine).is_empty());
}
