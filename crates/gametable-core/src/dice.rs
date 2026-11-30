//! The `/roll` chat command, shared by the lobby server (room and lobby chat) and practice games
//! so both parse and word rolls the same way.
//!
//! CardTable's `/roll` took a single die (`/roll d6`). GameTable adds a quantity (`/roll 3d6`)
//! and carries the individual results on the chat line (`diceRoll`) so every client can show
//! the same dice.

use crate::json::{JsonObject, JsonValue};
use crate::util::RandomIndexSource;

/// The most dice one `/roll` may throw.
pub const MAXIMUM_DICE_PER_ROLL: u32 = 20;
/// The fewest and most sides a die may have.
pub const MINIMUM_DIE_SIDES: u32 = 2;
pub const MAXIMUM_DIE_SIDES: u32 = 100_000;

/// The die sizes drawn as 3D dice.
pub const ANIMATED_DIE_SIDES: [u32; 6] = [4, 6, 8, 10, 12, 20];

/// The usage hint shown when `/roll` can't be read.
pub const ROLL_USAGE: &str = "Usage: /roll d6 or /roll 3d6 (1-20 dice; d4, d6, d8, d10, d12, d20, d100, ...)";

/// What `/roll` was asked to throw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiceRollRequest {
    pub count: u32,
    pub sides: u32,
}

/// A finished roll: one result per die, each in `1..=sides`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiceRoll {
    pub sides: u32,
    pub results: Vec<u32>,
}

/// Reads `/roll`'s argument: `d6`, `D20`, `3d6`, `20d4`, or a bare `6` (one die). Accepts 1 to
/// [`MAXIMUM_DICE_PER_ROLL`] dice of [`MINIMUM_DIE_SIDES`] to [`MAXIMUM_DIE_SIDES`] sides.
pub fn parse_roll_argument(argument: &str) -> Option<DiceRollRequest> {
    let lowered = argument.trim().to_lowercase();
    let (count_text, sides_text) = match lowered.split_once('d') {
        Some((count_text, sides_text)) => (count_text, sides_text),
        None => ("", lowered.as_str()),
    };
    let count = if count_text.is_empty() { 1 } else { parse_plain_number(count_text)? };
    let sides = parse_plain_number(sides_text)?;
    let count_allowed = (1..=MAXIMUM_DICE_PER_ROLL).contains(&count);
    let sides_allowed = (MINIMUM_DIE_SIDES..=MAXIMUM_DIE_SIDES).contains(&sides);
    (count_allowed && sides_allowed).then_some(DiceRollRequest { count, sides })
}

/// Reads `/roll ...` from a whole chat message; `None` when it isn't a readable roll.
pub fn parse_roll_command(message: &str) -> Option<DiceRollRequest> {
    let rest = message.trim().strip_prefix('/')?;
    let (command, argument) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    if !command.eq_ignore_ascii_case("roll") {
        return None;
    }
    parse_roll_argument(argument)
}

/// ASCII digits only (no sign), so `+6` or `6.0` are refused.
fn parse_plain_number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Whether dice of this size are drawn as 3D dice.
pub fn is_animated_die(sides: u32) -> bool {
    ANIMATED_DIE_SIDES.contains(&sides)
}

impl DiceRoll {
    /// Throws the requested dice.
    pub fn roll(request: DiceRollRequest, random: &mut dyn RandomIndexSource) -> DiceRoll {
        let results = (0..request.count).map(|_| random.random_from_one_to(request.sides as usize) as u32).collect();
        DiceRoll { sides: request.sides, results }
    }

    pub fn count(&self) -> usize {
        self.results.len()
    }

    pub fn total(&self) -> u64 {
        self.results.iter().map(|&result| u64::from(result)).sum()
    }

    /// `3d6`, or `d6` for a single die.
    pub fn dice_label(&self) -> String {
        if self.count() == 1 { format!("d{}", self.sides) } else { format!("{}d{}", self.count(), self.sides) }
    }

    /// The chat text: `rolled d6: 4` for one die (as CardTable wrote it), `rolled 3d6: 9 [1, 3, 5]`
    /// for several.
    pub fn chat_text(&self) -> String {
        if self.count() == 1 {
            return format!("rolled {}: {}", self.dice_label(), self.total());
        }
        let each_result = self.results.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        format!("rolled {}: {} [{each_result}]", self.dice_label(), self.total())
    }

    /// `{"sides":6,"results":[1,3,5]}`, carried on a chat line as `diceRoll`.
    pub fn to_json(&self) -> JsonValue {
        let results: Vec<JsonValue> = self.results.iter().map(|&result| JsonValue::from(result)).collect();
        JsonValue::Object(JsonObject::new().with("sides", self.sides).with("results", JsonValue::Array(results)))
    }

    /// Reads [`DiceRoll::to_json`]; refuses anything out of range so a bad line can't break the
    /// dice drawing.
    pub fn from_json(value: &JsonValue) -> Option<DiceRoll> {
        let sides = whole_number(value.get("sides")?)?;
        if !(MINIMUM_DIE_SIDES..=MAXIMUM_DIE_SIDES).contains(&sides) {
            return None;
        }
        let results = value.get("results")?.as_array()?.iter().map(whole_number).collect::<Option<Vec<u32>>>()?;
        let count_allowed = (1..=MAXIMUM_DICE_PER_ROLL as usize).contains(&results.len());
        let results_allowed = results.iter().all(|result| (1..=sides).contains(result));
        (count_allowed && results_allowed).then_some(DiceRoll { sides, results })
    }
}

fn whole_number(value: &JsonValue) -> Option<u32> {
    let number = value.as_f64()?;
    (number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number)).then_some(number as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::ParkMillerRandom;

    fn request(count: u32, sides: u32) -> Option<DiceRollRequest> {
        Some(DiceRollRequest { count, sides })
    }

    #[test]
    fn reads_counts_and_sizes() {
        assert_eq!(parse_roll_argument("d6"), request(1, 6));
        assert_eq!(parse_roll_argument("D20"), request(1, 20));
        assert_eq!(parse_roll_argument("6"), request(1, 6));
        assert_eq!(parse_roll_argument("3d6"), request(3, 6));
        assert_eq!(parse_roll_argument(" 20D4 "), request(20, 4));
        assert_eq!(parse_roll_argument("2d100000"), request(2, 100_000));
    }

    #[test]
    fn refuses_bad_rolls() {
        for argument in
            ["", "d", "3d", "0d6", "21d6", "d1", "d0", "d100001", "+8", "d+8", "2.5d6", "3 d6", "dabc", "-1d6"]
        {
            assert_eq!(parse_roll_argument(argument), None, "{argument:?}");
        }
    }

    #[test]
    fn reads_whole_commands() {
        assert_eq!(parse_roll_command("/roll 3d6"), request(3, 6));
        assert_eq!(parse_roll_command("  /ROLL d20  "), request(1, 20));
        assert_eq!(parse_roll_command("/roll"), None);
        assert_eq!(parse_roll_command("/rolld6"), None);
        assert_eq!(parse_roll_command("/flip"), None);
        assert_eq!(parse_roll_command("roll 3d6"), None);
    }

    #[test]
    fn words_one_die_as_before_and_several_with_each_result() {
        assert_eq!(DiceRoll { sides: 6, results: vec![4] }.chat_text(), "rolled d6: 4");
        assert_eq!(DiceRoll { sides: 6, results: vec![1, 3, 5] }.chat_text(), "rolled 3d6: 9 [1, 3, 5]");
    }

    #[test]
    fn rolls_within_range_and_round_trips_through_json() {
        let mut random = ParkMillerRandom::with_seed(7);
        let roll = DiceRoll::roll(DiceRollRequest { count: 20, sides: 6 }, &mut random);
        assert_eq!(roll.count(), 20);
        assert!(roll.results.iter().all(|result| (1..=6).contains(result)));
        assert_eq!(DiceRoll::from_json(&roll.to_json()), Some(roll));
    }

    #[test]
    fn refuses_out_of_range_json() {
        let bad = DiceRoll { sides: 6, results: vec![7] }.to_json();
        assert_eq!(DiceRoll::from_json(&bad), None);
        let empty = DiceRoll { sides: 6, results: vec![] }.to_json();
        assert_eq!(DiceRoll::from_json(&empty), None);
    }
}
