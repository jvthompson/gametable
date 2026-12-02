//! The `/flip` chat command, shared by the lobby server and practice games.
//!
//! CardTable's `/flip` only posted "flipped: Heads" or "flipped: Tails". GameTable also carries
//! the result on the chat line (`coinFlip: "heads"` or `"tails"`) so every client can show the
//! same coin landing.

use crate::json::JsonValue;
use crate::util::RandomIndexSource;

/// Seconds from a flip until the tossed coin has landed and settled on every client. The flip
/// goes into the game log then, not before, so the log doesn't give the result away.
pub const SECONDS_UNTIL_COIN_LANDS: f32 = 2.25;

/// The side a flipped coin lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoinSide {
    Heads,
    Tails,
}

impl CoinSide {
    /// Flips a coin.
    pub fn flip(random: &mut dyn RandomIndexSource) -> CoinSide {
        if random.random_from_one_to(2) == 1 { CoinSide::Heads } else { CoinSide::Tails }
    }

    /// "Heads" or "Tails", as shown to players.
    pub fn label(self) -> &'static str {
        match self {
            CoinSide::Heads => "Heads",
            CoinSide::Tails => "Tails",
        }
    }

    /// The chat line `/flip` posts, the same words CardTable used.
    pub fn chat_text(self) -> String {
        format!("flipped: {}", self.label())
    }

    /// What follows the flipper's name in the game log.
    pub fn log_text(self) -> String {
        format!("flipped a coin: {}.", self.label())
    }

    /// `"heads"` or `"tails"`, as carried on the chat line.
    pub fn to_json(self) -> JsonValue {
        match self {
            CoinSide::Heads => "heads".into(),
            CoinSide::Tails => "tails".into(),
        }
    }

    pub fn from_json(value: &JsonValue) -> Option<CoinSide> {
        match value.as_str()? {
            "heads" => Some(CoinSide::Heads),
            "tails" => Some(CoinSide::Tails),
            _ => None,
        }
    }
}

/// Whether a whole chat message is the `/flip` command (any case; anything after it is ignored,
/// as the lobby server does).
pub fn is_flip_command(message: &str) -> bool {
    let Some(rest) = message.trim().strip_prefix('/') else { return false };
    let command = rest.split(char::is_whitespace).next().unwrap_or("");
    command.eq_ignore_ascii_case("flip")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_commands_are_recognised() {
        assert!(is_flip_command("/flip"));
        assert!(is_flip_command("  /FLIP  "));
        assert!(is_flip_command("/flip please"));
        assert!(!is_flip_command("/flipper"));
        assert!(!is_flip_command("flip"));
        assert!(!is_flip_command("/roll d6"));
    }

    #[test]
    fn sides_round_trip_through_json() {
        for side in [CoinSide::Heads, CoinSide::Tails] {
            assert_eq!(CoinSide::from_json(&side.to_json()), Some(side));
        }
        assert_eq!(CoinSide::from_json(&"edge".into()), None);
        assert_eq!(CoinSide::Tails.chat_text(), "flipped: Tails");
    }
}
