//! Custom dice belong to whoever puts them on the table (a GameTable addition): only the owner
//! rolls, turns, moves, resizes or removes a die, and like cards they can give it to another
//! player or release it so anyone may use it, all checked by the host engine.

use gametable_core::host_engine::{HostEngine, HostTransport};
use gametable_core::json::{self, JsonValue};
use gametable_core::models::{BoardWidgetInstance, CustomDie, CustomDieColor, GameDefinition, PlayerInfo, PlayerRole};
use gametable_core::session::{DealOptions, Session, SessionEnvironment};

const DIE_INSTANCE: &str = "die-1";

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

fn players() -> Vec<PlayerInfo> {
    vec![
        PlayerInfo::new("ann", "Ann", PlayerRole::Host, 0xFF00_00FF),
        PlayerInfo::new("bob", "Bob", PlayerRole::Client, 0xFFFF_0000),
    ]
}

/// A game with one six-sided die, which Ann has put on the table.
fn engine_with_anns_die() -> (HostEngine, SilentTransport) {
    let mut game = GameDefinition::new("game", "Game");
    game.uses_custom_dice = true;
    game.custom_dice.push(CustomDie {
        id: "luke".into(),
        name: "Luke".into(),
        sides: 6,
        faces_text: String::new(),
        color: CustomDieColor::PlayerColor,
    });
    let session = Session::deal_from_zones(
        DealOptions {
            game,
            players: players(),
            local_player_id: "ann".to_string(),
            deck_configs_by_player_id: None,
            shared_deck_configs_by_zone_id: None,
            is_local_practice: false,
        },
        SessionEnvironment::system(),
    );
    let mut engine = HostEngine::new(session, "ann", None);
    let mut transport = SilentTransport { roster: players() };
    send(
        &mut engine,
        &mut transport,
        "ann",
        "requestCreateCustomDie",
        r#"{"instanceId":"die-1","customDieId":"luke","x":0.5,"y":0.5}"#,
    );
    (engine, transport)
}

fn send(engine: &mut HostEngine, transport: &mut SilentTransport, from: &str, message_type: &str, payload: &str) {
    engine.handle_message(from, message_type, &json::decode(payload).unwrap(), transport);
}

fn die(engine: &HostEngine) -> Option<&BoardWidgetInstance> {
    engine.session.state().widget_by_id(DIE_INSTANCE)
}

fn roll(engine: &mut HostEngine, transport: &mut SilentTransport, from: &str) {
    send(engine, transport, from, "requestRollCustomDice", r#"{"instanceIds":["die-1"]}"#);
}

fn give(engine: &mut HostEngine, transport: &mut SilentTransport, from: &str, new_owner: Option<&str>) {
    let owner = new_owner.map_or("null".to_string(), |owner| format!("\"{owner}\""));
    send(engine, transport, from, "requestGiveCustomDie", &format!(r#"{{"instanceId":"die-1","newOwnerId":{owner}}}"#));
}

#[test]
fn a_die_belongs_to_whoever_put_it_down_and_others_cannot_use_it() {
    let (mut engine, mut transport) = engine_with_anns_die();
    assert_eq!(die(&engine).unwrap().owner_id.as_deref(), Some("ann"));

    roll(&mut engine, &mut transport, "bob");
    send(&mut engine, &mut transport, "bob", "requestSetCustomDieFace", r#"{"instanceId":"die-1","face":4}"#);
    send(&mut engine, &mut transport, "bob", "requestMoveWidget", r#"{"instanceId":"die-1","x":0.1,"y":0.1}"#);
    send(&mut engine, &mut transport, "bob", "requestSetWidgetSize", r#"{"instanceId":"die-1","sizeOverride":2}"#);
    give(&mut engine, &mut transport, "bob", Some("bob"));
    send(&mut engine, &mut transport, "bob", "requestDeleteWidget", r#"{"instanceId":"die-1"}"#);
    let untouched = die(&engine).expect("Bob can't remove Ann's die");
    assert_eq!(untouched.roll_count, 0, "Bob can't roll it");
    assert_eq!(untouched.value, 1.0, "Bob can't turn it");
    assert_eq!((untouched.x, untouched.y), (0.5, 0.5), "Bob can't move it");
    assert!(untouched.size_override.is_none(), "Bob can't resize it");
    assert_eq!(untouched.owner_id.as_deref(), Some("ann"), "Bob can't take it");

    roll(&mut engine, &mut transport, "ann");
    send(&mut engine, &mut transport, "ann", "requestSetCustomDieFace", r#"{"instanceId":"die-1","face":4}"#);
    send(&mut engine, &mut transport, "ann", "requestMoveWidget", r#"{"instanceId":"die-1","x":0.1,"y":0.1}"#);
    let used = die(&engine).unwrap();
    assert_eq!(used.roll_count, 1);
    assert_eq!(used.value, 4.0);
    assert_eq!((used.x, used.y), (0.1, 0.1));
}

#[test]
fn a_die_can_be_given_away_released_and_taken() {
    let (mut engine, mut transport) = engine_with_anns_die();

    give(&mut engine, &mut transport, "ann", Some("nobody"));
    assert_eq!(die(&engine).unwrap().owner_id.as_deref(), Some("ann"), "only a player at the table can get it");

    give(&mut engine, &mut transport, "ann", Some("bob"));
    assert_eq!(die(&engine).unwrap().owner_id.as_deref(), Some("bob"));
    roll(&mut engine, &mut transport, "ann");
    assert_eq!(die(&engine).unwrap().roll_count, 0, "Ann gave it away, so she can't roll it now");
    roll(&mut engine, &mut transport, "bob");
    assert_eq!(die(&engine).unwrap().roll_count, 1);

    give(&mut engine, &mut transport, "bob", None);
    assert_eq!(die(&engine).unwrap().owner_id, None, "released");
    roll(&mut engine, &mut transport, "ann");
    assert_eq!(die(&engine).unwrap().roll_count, 2, "anyone may roll a released die");

    give(&mut engine, &mut transport, "ann", Some("ann"));
    assert_eq!(die(&engine).unwrap().owner_id.as_deref(), Some("ann"), "a released die can be taken");
    roll(&mut engine, &mut transport, "bob");
    assert_eq!(die(&engine).unwrap().roll_count, 2, "and is Ann's alone again");

    // The current owner may remove a die even if someone else put it down.
    give(&mut engine, &mut transport, "ann", Some("bob"));
    send(&mut engine, &mut transport, "bob", "requestDeleteWidget", r#"{"instanceId":"die-1"}"#);
    assert!(die(&engine).is_none());
}
