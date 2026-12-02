//! `/flip` goes into the game log only once the coin every player sees has landed.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use gametable_core::coin::{CoinSide, SECONDS_UNTIL_COIN_LANDS};
use gametable_core::json;
use gametable_core::models::GameDefinition;
use gametable_core::session::{Session, SessionEnvironment};
use gametable_core::util::SystemRandom;

#[test]
fn a_flip_is_logged_once_the_coin_has_landed() {
    let clock = Arc::new(Mutex::new(100.0_f64));
    let clock_for_session = Arc::clone(&clock);
    let environment = SessionEnvironment {
        now_seconds: Box::new(move || *clock_for_session.lock().unwrap()),
        random: Box::new(SystemRandom),
        new_instance_id: Box::new(|| "id".to_string()),
    };
    let game = GameDefinition::from_json(&json::decode(r#"{"id":"g","name":"G","cards":[]}"#).unwrap()).unwrap();
    let mut session = Session::new(game, "a", state(vec![player("a", "Ann")], Vec::new()), true, environment);

    session.log_coin_flip_once_landed("Ann", CoinSide::Tails);
    let notifications_before = session.notification_count();
    session.update();
    assert!(session.state().log.is_empty(), "logged before the coin landed");

    *clock.lock().unwrap() += f64::from(SECONDS_UNTIL_COIN_LANDS) - 0.05;
    session.update();
    assert!(session.state().log.is_empty(), "logged before the coin landed");

    *clock.lock().unwrap() += 0.1;
    session.update();
    let messages: Vec<&str> = session.state().log.iter().map(|entry| entry.message.as_str()).collect();
    assert_eq!(messages, ["Ann flipped a coin: Tails."]);
    assert!(session.notification_count() > notifications_before, "players are sent the new log entry");
}
