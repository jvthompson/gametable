//! Custom dice a game defines (a GameTable addition): glyphs (small images such as a sword or a
//! coin) and dice whose faces show amounts of those glyphs, for games like Star Wars Destiny,
//! Dice Masters or Dragon Dice.
//!
//! A die's faces are written as text, one face per comma: `1S, 1C, 1S 1C, 2S 1C, 0, +2S`. Each
//! face lists entries separated by spaces; an entry is an optional `+` or `-`, an optional
//! amount, then a glyph id (`2S`, `+1C`, `-1S`, or just `S`). A face of `0` is blank.
//!
//! The amount may be `X` for a value the card's text decides (`XS`, `+XS`); an entry that is
//! itself a glyph id is always read as that glyph, so ids starting with `X` still work. An entry
//! starting with `^` is a cost to resolve the face, drawn small in its corner: `2S ^1C` is two
//! swords that cost one coin. A cost needs an amount (`^1C` or `^XC`).

use std::fmt;

use super::ModelError;
use super::json_fields::{FieldReader, SparseObjectWriter};
use crate::color::{ArgbColor, color_from_hex, hex_from_color};
use crate::json::JsonValue;

/// The longest a glyph id may be.
pub const MAXIMUM_GLYPH_ID_LENGTH: usize = 5;
/// The die sizes a custom die may have (the shapes that can be drawn).
pub const CUSTOM_DIE_SIDES: [u32; 6] = [4, 6, 8, 10, 12, 20];

/// A small picture used on die faces.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CustomGlyph {
    /// What face text calls it, e.g. `S`. 1 to 5 characters.
    pub glyph_id: String,
    /// What it stands for, e.g. `Sword`.
    pub name: String,
    /// Relative to the game's `_glyphs/` folder.
    pub image_path: Option<String>,
    /// Drawn in the die's number colour (every visible pixel) rather than as it is.
    pub colorable: bool,
}

impl CustomGlyph {
    pub fn from_json(value: &JsonValue) -> Result<Self, ModelError> {
        let fields = FieldReader::new(value, "CustomGlyph")?;
        Ok(Self {
            glyph_id: fields.required_string("glyphId")?,
            name: fields.optional_string("name")?.unwrap_or_default(),
            image_path: fields.optional_string("imagePath")?,
            colorable: fields.flag_is_exactly_true("colorable"),
        })
    }

    pub fn to_json(&self) -> JsonValue {
        SparseObjectWriter::new()
            .field("glyphId", &self.glyph_id)
            .field("name", &self.name)
            .optional("imagePath", self.image_path.as_ref())
            .flag_when_true("colorable", self.colorable)
            .finish_value()
    }
}

/// Why a glyph id can't be used, or `None` when it can. Ids are 1-5 characters, start with a
/// letter or symbol (not a digit, `+` or `-`, which begin an amount) and hold no spaces or commas.
pub fn glyph_id_problem(glyph_id: &str) -> Option<&'static str> {
    let length = glyph_id.chars().count();
    if length == 0 {
        return Some("Enter an id");
    }
    if length > MAXIMUM_GLYPH_ID_LENGTH {
        return Some("At most 5 characters");
    }
    if glyph_id.chars().any(|character| character.is_whitespace() || character == ',') {
        return Some("No spaces or commas");
    }
    if glyph_id.starts_with(|character: char| {
        character.is_ascii_digit() || character == '+' || character == '-' || character == COST_MARKER
    }) {
        return Some("Can't start with a digit, +, - or ^");
    }
    None
}

/// What colour a custom die is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CustomDieColor {
    /// The colour of the player who put it on the table.
    #[default]
    PlayerColor,
    Fixed(ArgbColor),
}

/// A die a game defines.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomDie {
    pub id: String,
    pub name: String,
    /// One of [`CUSTOM_DIE_SIDES`].
    pub sides: u32,
    /// The faces as typed in the Dice Editor (see the module notes).
    pub faces_text: String,
    pub color: CustomDieColor,
}

impl Default for CustomDie {
    fn default() -> Self {
        CustomDie {
            id: String::new(),
            name: String::new(),
            sides: 6,
            faces_text: String::new(),
            color: CustomDieColor::PlayerColor,
        }
    }
}

impl CustomDie {
    pub fn from_json(value: &JsonValue) -> Result<Self, ModelError> {
        let fields = FieldReader::new(value, "CustomDie")?;
        let sides = fields.optional_whole_number("sides")?.unwrap_or(6);
        let color = match fields.optional_string("colorHex")?.as_deref().and_then(color_from_hex) {
            Some(color) => CustomDieColor::Fixed(color),
            None => CustomDieColor::PlayerColor,
        };
        Ok(Self {
            id: fields.required_string("id")?,
            name: fields.optional_string("name")?.unwrap_or_default(),
            sides: u32::try_from(sides).unwrap_or(6),
            faces_text: fields.optional_string("faces")?.unwrap_or_default(),
            color,
        })
    }

    pub fn to_json(&self) -> JsonValue {
        let color_hex = match self.color {
            CustomDieColor::PlayerColor => None,
            CustomDieColor::Fixed(color) => Some(format!("#{}", hex_from_color(color))),
        };
        SparseObjectWriter::new()
            .field("id", &self.id)
            .field("name", &self.name)
            .field("sides", self.sides)
            .field("faces", &self.faces_text)
            .optional("colorHex", color_hex)
            .finish_value()
    }

    /// The faces, or why they can't be read with these glyphs.
    pub fn faces(&self, glyphs: &[CustomGlyph]) -> Result<Vec<DieFaceContent>, FaceError> {
        parse_die_faces(&self.faces_text, self.sides, glyphs)
    }
}

/// Starts a face entry that is a cost (`^1C`).
pub const COST_MARKER: char = '^';
/// The amount that means "a value the card decides".
const VARIABLE_AMOUNT_LETTER: char = 'X';

/// How many of a glyph an entry shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaceAmount {
    Number(i32),
    /// `X`: the card's text says what it is. `negative` for `-X`.
    Variable {
        negative: bool,
    },
}

/// One entry on a face: an amount of a glyph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceEntry {
    /// `None` when the face shows the glyph alone (`S`).
    pub amount: Option<FaceAmount>,
    /// Written with `+` or `-` (`+2`, `-1`, `+X`), so drawn with its sign.
    pub signed: bool,
    pub glyph_id: String,
}

impl FaceEntry {
    /// The amount as drawn: `2`, `+2`, `-1`, `X`, `+X`, `-X`, or nothing.
    pub fn amount_label(&self) -> String {
        match self.amount {
            None => String::new(),
            Some(FaceAmount::Number(amount)) if self.signed && amount >= 0 => format!("+{amount}"),
            Some(FaceAmount::Number(amount)) => amount.to_string(),
            Some(FaceAmount::Variable { negative: true }) => "-X".to_string(),
            Some(FaceAmount::Variable { negative: false }) if self.signed => "+X".to_string(),
            Some(FaceAmount::Variable { negative: false }) => "X".to_string(),
        }
    }

    /// `2 Sword`, `X Sword` or just `Sword`.
    fn describe(&self, glyphs: &[CustomGlyph]) -> String {
        let glyph_name = glyphs
            .iter()
            .find(|glyph| glyph.glyph_id == self.glyph_id)
            .map(|glyph| if glyph.name.is_empty() { glyph.glyph_id.as_str() } else { glyph.name.as_str() })
            .unwrap_or(self.glyph_id.as_str());
        let amount = self.amount_label();
        if amount.is_empty() { glyph_name.to_string() } else { format!("{amount} {glyph_name}") }
    }
}

/// What one face shows: its entries top to bottom (nothing for a blank face) and what it costs
/// to resolve.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DieFaceContent {
    pub entries: Vec<FaceEntry>,
    /// Written `^1C`; drawn small in the face's corner.
    pub costs: Vec<FaceEntry>,
}

impl DieFaceContent {
    pub fn is_blank(&self) -> bool {
        self.entries.is_empty()
    }

    /// Words for the game log and menus: `2 Sword + 1 Coin`, `Special`, `Blank`,
    /// `2 Sword (cost 1 Coin)`.
    pub fn describe(&self, glyphs: &[CustomGlyph]) -> String {
        let shown = if self.is_blank() {
            "Blank".to_string()
        } else {
            self.entries.iter().map(|entry| entry.describe(glyphs)).collect::<Vec<_>>().join(" + ")
        };
        if self.costs.is_empty() {
            return shown;
        }
        let costs: Vec<String> = self.costs.iter().map(|cost| cost.describe(glyphs)).collect();
        format!("{shown} (cost {})", costs.join(" + "))
    }
}

/// Why a die's face text can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaceError {
    WrongFaceCount {
        expected: u32,
        found: usize,
    },
    /// A face with nothing in it (between two commas). Write `0` for a blank face.
    EmptyFace {
        face_number: usize,
    },
    BadEntry {
        face_number: usize,
        entry: String,
    },
    UnknownGlyph {
        face_number: usize,
        glyph_id: String,
    },
}

impl fmt::Display for FaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FaceError::WrongFaceCount { expected, found } => {
                let plural = if *found == 1 { "" } else { "s" };
                write!(formatter, "A d{expected} needs {expected} faces; found {found} face{plural}")
            }
            FaceError::EmptyFace { face_number } => {
                write!(formatter, "Face {face_number} is empty (use 0 for a blank face)")
            }
            FaceError::BadEntry { face_number, entry } => {
                write!(formatter, "Face {face_number}: can't read \"{entry}\" (write e.g. 2S, +1C or S)")
            }
            FaceError::UnknownGlyph { face_number, glyph_id } => {
                write!(formatter, "Face {face_number}: no glyph with the id \"{glyph_id}\"")
            }
        }
    }
}

impl std::error::Error for FaceError {}

/// Reads a die's face text (see the module notes), checking it has `sides` faces and only uses
/// these glyphs.
pub fn parse_die_faces(faces_text: &str, sides: u32, glyphs: &[CustomGlyph]) -> Result<Vec<DieFaceContent>, FaceError> {
    let face_texts: Vec<&str> =
        if faces_text.trim().is_empty() { Vec::new() } else { faces_text.split(',').map(str::trim).collect() };
    let mut faces = Vec::with_capacity(face_texts.len());
    for (index, face_text) in face_texts.iter().enumerate() {
        faces.push(parse_face(index + 1, face_text, glyphs)?);
    }
    if faces.len() != sides as usize {
        return Err(FaceError::WrongFaceCount { expected: sides, found: faces.len() });
    }
    Ok(faces)
}

fn parse_face(face_number: usize, face_text: &str, glyphs: &[CustomGlyph]) -> Result<DieFaceContent, FaceError> {
    if face_text.is_empty() {
        return Err(FaceError::EmptyFace { face_number });
    }
    let mut face = DieFaceContent::default();
    if face_text == "0" {
        return Ok(face);
    }
    for entry_text in face_text.split_whitespace() {
        let bad_entry = || FaceError::BadEntry { face_number, entry: entry_text.to_string() };
        let (is_cost, without_cost_marker) = match entry_text.strip_prefix(COST_MARKER) {
            Some(rest) => (true, rest),
            None => (false, entry_text),
        };
        let entry = parse_face_entry(face_number, without_cost_marker, glyphs).map_err(|error| match error {
            FaceError::BadEntry { .. } => bad_entry(),
            other => other,
        })?;
        if is_cost {
            if entry.amount.is_none() {
                return Err(bad_entry());
            }
            face.costs.push(entry);
        } else {
            face.entries.push(entry);
        }
    }
    // A face that is only a cost has nothing to pay for.
    if face.entries.is_empty() {
        return Err(FaceError::BadEntry { face_number, entry: face_text.to_string() });
    }
    Ok(face)
}

/// One entry without its cost marker: `[+|-][digits|X]glyph`, or a glyph id alone.
fn parse_face_entry(face_number: usize, entry_text: &str, glyphs: &[CustomGlyph]) -> Result<FaceEntry, FaceError> {
    let bad_entry = || FaceError::BadEntry { face_number, entry: entry_text.to_string() };
    let is_known_glyph = |glyph_id: &str| glyphs.iter().any(|glyph| glyph.glyph_id == glyph_id);
    let (signed, negative, after_sign) = match entry_text.chars().next() {
        Some('+') => (true, false, &entry_text[1..]),
        Some('-') => (true, true, &entry_text[1..]),
        _ => (false, false, entry_text),
    };
    let digit_count = after_sign.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, after_digits) = after_sign.split_at(digit_count);
    let (amount, glyph_id) = if !digits.is_empty() {
        let magnitude: i32 = digits.parse().map_err(|_| bad_entry())?;
        (Some(FaceAmount::Number(if negative { -magnitude } else { magnitude })), after_digits)
    } else if is_known_glyph(after_sign) {
        (None, after_sign)
    } else if let Some(after_variable) =
        after_sign.strip_prefix(VARIABLE_AMOUNT_LETTER).filter(|rest| is_known_glyph(rest))
    {
        (Some(FaceAmount::Variable { negative }), after_variable)
    } else {
        (None, after_sign)
    };
    if glyph_id.is_empty() || (signed && amount.is_none()) {
        return Err(bad_entry());
    }
    if !is_known_glyph(glyph_id) {
        return Err(FaceError::UnknownGlyph { face_number, glyph_id: glyph_id.to_string() });
    }
    Ok(FaceEntry { amount, signed, glyph_id: glyph_id.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs() -> Vec<CustomGlyph> {
        ["S", "C", "Sp"]
            .iter()
            .zip(["Sword", "Coin", "Special"])
            .map(|(id, name)| CustomGlyph {
                glyph_id: id.to_string(),
                name: name.to_string(),
                image_path: None,
                colorable: false,
            })
            .collect()
    }

    fn entry(amount: Option<i32>, signed: bool, glyph_id: &str) -> FaceEntry {
        FaceEntry { amount: amount.map(FaceAmount::Number), signed, glyph_id: glyph_id.to_string() }
    }

    fn variable_entry(negative: bool, signed: bool, glyph_id: &str) -> FaceEntry {
        FaceEntry { amount: Some(FaceAmount::Variable { negative }), signed, glyph_id: glyph_id.to_string() }
    }

    #[test]
    fn reads_variable_amounts_and_keeps_glyphs_that_start_with_x() {
        let mut glyphs = glyphs();
        glyphs.push(CustomGlyph {
            glyph_id: "Xp".into(),
            name: "Experience".into(),
            image_path: None,
            colorable: false,
        });
        let faces = parse_die_faces("XS, +XC, -XS, Xp, 2Xp, XXp", 6, &glyphs).expect("faces");
        assert_eq!(faces[0].entries, vec![variable_entry(false, false, "S")]);
        assert_eq!(faces[1].entries, vec![variable_entry(false, true, "C")]);
        assert_eq!(faces[2].entries, vec![variable_entry(true, true, "S")]);
        assert_eq!(faces[3].entries, vec![entry(None, false, "Xp")]);
        assert_eq!(faces[4].entries, vec![entry(Some(2), false, "Xp")]);
        assert_eq!(faces[5].entries, vec![variable_entry(false, false, "Xp")]);
        assert_eq!(faces[0].entries[0].amount_label(), "X");
        assert_eq!(faces[1].entries[0].amount_label(), "+X");
        assert_eq!(faces[2].entries[0].amount_label(), "-X");
        assert_eq!(faces[0].describe(&glyphs), "X Sword");
        assert_eq!(
            parse_die_faces("XQ, 1S, 1S, 1S", 4, &glyphs),
            Err(FaceError::UnknownGlyph { face_number: 1, glyph_id: "XQ".into() })
        );
    }

    #[test]
    fn reads_costs() {
        let faces = parse_die_faces("2S ^1C, +1S ^XC, 1S 1C ^2S, 0", 4, &glyphs()).expect("faces");
        assert_eq!(faces[0].entries, vec![entry(Some(2), false, "S")]);
        assert_eq!(faces[0].costs, vec![entry(Some(1), false, "C")]);
        assert_eq!(faces[1].costs, vec![variable_entry(false, false, "C")]);
        assert_eq!(faces[2].entries.len(), 2);
        assert!(faces[3].costs.is_empty() && faces[3].is_blank());
        assert_eq!(faces[0].describe(&glyphs()), "2 Sword (cost 1 Coin)");
        assert_eq!(faces[2].describe(&glyphs()), "1 Sword + 1 Coin (cost 2 Sword)");
        for bad in ["^", "^C", "^1C", "1S ^+"] {
            assert!(
                matches!(
                    parse_die_faces(&format!("1S, {bad}, 1C, 1C"), 4, &glyphs()),
                    Err(FaceError::BadEntry { face_number: 2, .. })
                ),
                "{bad}"
            );
        }
        assert_eq!(
            parse_die_faces("1S, 1S ^1Q, 1C, 1C", 4, &glyphs()),
            Err(FaceError::UnknownGlyph { face_number: 2, glyph_id: "Q".into() })
        );
        assert!(glyph_id_problem("^A").is_some());
    }

    #[test]
    fn reads_amounts_signs_bare_glyphs_and_blank_faces() {
        let faces = parse_die_faces("1S, 1C, 1S 1C, 2S 1C, 0, +2S -1C Sp", 6, &glyphs()).expect("faces");
        assert_eq!(faces[0].entries, vec![entry(Some(1), false, "S")]);
        assert_eq!(faces[2].entries, vec![entry(Some(1), false, "S"), entry(Some(1), false, "C")]);
        assert!(faces[4].is_blank());
        assert_eq!(
            faces[5].entries,
            vec![entry(Some(2), true, "S"), entry(Some(-1), true, "C"), entry(None, false, "Sp")]
        );
        assert_eq!(faces[5].entries[0].amount_label(), "+2");
        assert_eq!(faces[5].entries[1].amount_label(), "-1");
        assert_eq!(faces[0].entries[0].amount_label(), "1");
        assert_eq!(faces[3].describe(&glyphs()), "2 Sword + 1 Coin");
        assert_eq!(faces[4].describe(&glyphs()), "Blank");
        assert_eq!(faces[5].describe(&glyphs()), "+2 Sword + -1 Coin + Special");
    }

    #[test]
    fn explains_what_is_wrong() {
        // Five faces written for a six-sided die.
        assert_eq!(
            parse_die_faces("1S, 1C, 1S 1C, 2S 1C, 0", 6, &glyphs()),
            Err(FaceError::WrongFaceCount { expected: 6, found: 5 })
        );
        assert_eq!(parse_die_faces("", 6, &glyphs()), Err(FaceError::WrongFaceCount { expected: 6, found: 0 }));
        assert_eq!(parse_die_faces("1S, , 1C, 1C", 4, &glyphs()), Err(FaceError::EmptyFace { face_number: 2 }));
        assert_eq!(
            parse_die_faces("1S, 2X, 1C, 1C", 4, &glyphs()),
            Err(FaceError::UnknownGlyph { face_number: 2, glyph_id: "X".into() })
        );
        for bad in ["2", "+S", "+", "-"] {
            assert_eq!(
                parse_die_faces(&format!("1S, {bad}, 1C, 1C"), 4, &glyphs()),
                Err(FaceError::BadEntry { face_number: 2, entry: bad.into() }),
                "{bad}"
            );
        }
    }

    #[test]
    fn checks_glyph_ids() {
        assert_eq!(glyph_id_problem("S"), None);
        assert_eq!(glyph_id_problem("Res"), None);
        assert!(glyph_id_problem("").is_some());
        assert!(glyph_id_problem("ABCDEF").is_some());
        assert!(glyph_id_problem("2S").is_some());
        assert!(glyph_id_problem("+S").is_some());
        assert!(glyph_id_problem("A B").is_some());
        assert!(glyph_id_problem("A,B").is_some());
    }

    #[test]
    fn round_trips_through_json_and_omits_defaults() {
        let glyph = CustomGlyph { glyph_id: "S".into(), name: "Sword".into(), image_path: None, colorable: false };
        assert_eq!(crate::json::encode_compact(&glyph.to_json()).unwrap(), r#"{"glyphId":"S","name":"Sword"}"#);
        let colorable = CustomGlyph { image_path: Some("sword.png".into()), colorable: true, ..glyph };
        assert_eq!(CustomGlyph::from_json(&colorable.to_json()), Ok(colorable));

        let die = CustomDie {
            id: "d1".into(),
            name: "Luke".into(),
            sides: 6,
            faces_text: "1S, 1C, 1S 1C, 2S 1C, 0, Sp".into(),
            color: CustomDieColor::PlayerColor,
        };
        assert!(!crate::json::encode_compact(&die.to_json()).unwrap().contains("colorHex"));
        assert_eq!(CustomDie::from_json(&die.to_json()), Ok(die.clone()));
        let red = CustomDie { color: CustomDieColor::Fixed(0xFFD32F2F), ..die };
        assert_eq!(CustomDie::from_json(&red.to_json()), Ok(red));
    }
}
