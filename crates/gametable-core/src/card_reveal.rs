//! Revealing a card from hand (GameTable addition): a player shows one card in their hand to
//! everyone or to one other player without playing it.
//!
//! The revealer asks the host with `requestRevealCardFromHand {instanceId, toPlayerId?}`. The host
//! checks the card is in the revealer's hand, logs the reveal and sends `cardRevealed` to the
//! players it was shown to, who see the card until they dismiss it. Hosts that don't know the
//! request (the Go server, LÖVE hosts) ignore it.

use crate::json::{JsonObject, JsonValue};

/// One card shown from a player's hand.
#[derive(Debug, Clone, PartialEq)]
pub struct CardReveal {
    pub revealer_id: String,
    pub revealer_name: String,
    /// The revealed card's definition, so players who can't see the hand can draw it.
    pub definition_id: String,
    /// `None` when it was shown to everyone.
    pub shown_to_player_id: Option<String>,
}

impl CardReveal {
    /// The `cardRevealed` payload.
    pub fn to_json(&self) -> JsonValue {
        let mut payload = JsonObject::new()
            .with("playerId", self.revealer_id.as_str())
            .with("playerName", self.revealer_name.as_str())
            .with("definitionId", self.definition_id.as_str());
        if let Some(shown_to) = &self.shown_to_player_id {
            payload.insert("toPlayerId", shown_to.as_str());
        }
        JsonValue::Object(payload)
    }

    /// Reads a `cardRevealed` payload; `None` when it names no player or card.
    pub fn from_json(payload: &JsonValue) -> Option<CardReveal> {
        let text = |key: &str| payload.get(key).and_then(JsonValue::as_str).map(str::to_string);
        let revealer_id = text("playerId").filter(|id| !id.is_empty())?;
        let definition_id = text("definitionId").filter(|id| !id.is_empty())?;
        Some(CardReveal {
            revealer_name: text("playerName").unwrap_or_else(|| revealer_id.clone()),
            revealer_id,
            definition_id,
            shown_to_player_id: text("toPlayerId"),
        })
    }

    /// The reveal window's heading.
    pub fn heading(&self) -> String {
        format!("{} revealed card from hand.", self.revealer_name)
    }
}

/// What follows the revealer's name in the game log. A card shown to everyone is named; one
/// shown to a single player isn't, so the log doesn't tell the others what it was.
pub fn log_text(card_title: &str, shown_to_player_name: Option<&str>) -> String {
    match shown_to_player_name {
        None => format!("revealed {card_title} from hand."),
        Some(player_name) => format!("revealed a card from hand to {player_name}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reveal_round_trips_through_json() {
        for shown_to_player_id in [None, Some("bob".to_string())] {
            let reveal = CardReveal {
                revealer_id: "ann".into(),
                revealer_name: "Ann".into(),
                definition_id: "luke".into(),
                shown_to_player_id,
            };
            assert_eq!(CardReveal::from_json(&reveal.to_json()), Some(reveal));
        }
        assert_eq!(CardReveal::from_json(&JsonValue::Object(JsonObject::new().with("playerId", "ann"))), None);
    }

    #[test]
    fn the_log_names_the_card_only_when_everyone_saw_it() {
        assert_eq!(log_text("Luke Skywalker", None), "revealed Luke Skywalker from hand.");
        assert_eq!(log_text("Luke Skywalker", Some("Bob")), "revealed a card from hand to Bob.");
    }

    #[test]
    fn the_heading_names_the_revealer() {
        let reveal = CardReveal {
            revealer_id: "ann".into(),
            revealer_name: "Ann".into(),
            definition_id: "luke".into(),
            shown_to_player_id: None,
        };
        assert_eq!(reveal.heading(), "Ann revealed card from hand.");
    }
}
