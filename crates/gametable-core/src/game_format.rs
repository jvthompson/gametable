//! How a game is laid out in its folder (game format 2).
//!
//! Format 1 kept the whole game in one `gamedef.json`: every card of every set, every scenario. Format 2
//! cuts the same JSON into pieces so each can be replaced, sent and saved on its own:
//!
//! ```text
//! gamedef.json                  the manifest: everything except cards and scenario bodies, plus an index
//! <setId>/cards.json            one set's cards, beside its art
//! cards.json                    the cards of a game that has no sets
//! _scenarios/<scenarioId>.json  one scenario
//! ```
//!
//! A card's extra data keeps its text in memory, but a value of a declared whole-number, decimal or true/false
//! field is written as a JSON number or `true`/`false` when that gives back exactly the same text.
//!
//! The manifest says `"formatVersion": 2`; a file without that is format 1 and is still read. The cut is
//! made on the game's JSON (the same JSON that goes over the wire and into autosave drafts), so putting the
//! pieces back together gives exactly the single-document JSON, and the rest of the program never sees the
//! difference. This module has no file access: callers pass in a function that reads one file.

use std::collections::HashMap;

use crate::json::{self, JsonObject, JsonValue};
use crate::models::{FieldDefinition, FieldKind, value_as_text};

/// The format this build writes.
pub const FORMAT_VERSION: i64 = 2;
/// The manifest's file name (the game's `gamedef.json` in either format).
pub const MANIFEST_FILE_NAME: &str = "gamedef.json";
/// Where a format 1 `gamedef.json` is kept when a game is converted.
pub const FORMAT_1_BACKUP_FILE_NAME: &str = "gamedef.v1.json.bak";
/// A set's cards, inside the set's folder (and a set-less game's cards, in the game folder).
pub const CARDS_FILE_NAME: &str = "cards.json";
/// The folder holding one file per scenario.
pub const SCENARIO_FOLDER_NAME: &str = "_scenarios";

/// One file of a game in format 2.
#[derive(Debug, Clone, PartialEq)]
pub struct GameFile {
    /// Relative to the game folder, with `/` separators.
    pub path: String,
    pub contents: JsonValue,
}

/// A game cut into its files; the manifest (`gamedef.json`) comes first.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitGame {
    pub files: Vec<GameFile>,
}

/// The format a `gamedef.json` is written in: its `formatVersion`, or 1 when it has none.
pub fn format_version(manifest: &JsonValue) -> i64 {
    manifest.get("formatVersion").and_then(JsonValue::as_f64).map_or(1, |version| version as i64)
}

/// Whether a path read from a game file stays inside the game folder.
pub fn is_safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Cuts a game's single-document JSON (what `GameDefinition::to_json` makes) into format 2 files.
pub fn split_game(game: &JsonValue) -> SplitGame {
    let Some(source) = game.as_object() else {
        return SplitGame { files: vec![GameFile { path: MANIFEST_FILE_NAME.to_string(), contents: game.clone() }] };
    };
    let mut manifest = JsonObject::new().with("formatVersion", FORMAT_VERSION);
    let mut files = Vec::new();
    let mut names = FileNames::default();
    let typed_fields = typed_fields_of(game);
    for (key, value) in source.iter() {
        match (key.as_str(), value) {
            ("sets", JsonValue::Array(sets)) => {
                let mut index = Vec::with_capacity(sets.len());
                for set in sets {
                    let Some(set) = set.as_object() else {
                        index.push(set.clone());
                        continue;
                    };
                    let mut entry = set.clone();
                    let mut cards = entry.remove("cards").unwrap_or_else(|| JsonValue::Array(Vec::new()));
                    store_typed_values(&mut cards, &typed_fields);
                    let id = set.get("id").and_then(JsonValue::as_str).unwrap_or_default();
                    let path = format!("{}/{CARDS_FILE_NAME}", names.folder_for(id));
                    entry.insert("cardCount", cards.as_array().map_or(0, Vec::len));
                    entry.insert("file", path.as_str());
                    files.push(GameFile { path, contents: JsonObject::new().with("cards", cards).into() });
                    index.push(entry.into());
                }
                manifest.insert("sets", JsonValue::Array(index));
            }
            ("cards", cards @ JsonValue::Array(list)) if !list.is_empty() => {
                manifest.insert("cardsFile", CARDS_FILE_NAME);
                let mut cards = cards.clone();
                store_typed_values(&mut cards, &typed_fields);
                files.push(GameFile {
                    path: CARDS_FILE_NAME.to_string(),
                    contents: JsonObject::new().with("cards", cards).into(),
                });
            }
            ("scenarios", JsonValue::Array(scenarios)) => {
                let mut index = Vec::with_capacity(scenarios.len());
                for scenario in scenarios {
                    let id = scenario.get("id").and_then(JsonValue::as_str).unwrap_or_default();
                    let name = scenario.get("name").and_then(JsonValue::as_str).unwrap_or_default();
                    let path = format!("{SCENARIO_FOLDER_NAME}/{}.json", names.scenario_file_stem_for(id));
                    index.push(JsonObject::new().with("id", id).with("name", name).with("file", path.as_str()).into());
                    files.push(GameFile { path, contents: scenario.clone() });
                }
                manifest.insert("scenarios", JsonValue::Array(index));
            }
            _ => manifest.insert(key.as_str(), value.clone()),
        }
    }
    files.insert(0, GameFile { path: MANIFEST_FILE_NAME.to_string(), contents: manifest.into() });
    SplitGame { files }
}

/// Puts a manifest and its files back together as the single-document JSON of a game. A format 1 file
/// is already that document and comes back unchanged; `read_file` is asked for each piece a format 2
/// manifest lists (paths relative to the game folder) and gives its bytes or a reason it could not.
pub fn assemble_game(
    manifest: JsonValue,
    read_file: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<JsonValue, String> {
    let version = format_version(&manifest);
    if version < FORMAT_VERSION {
        return Ok(manifest);
    }
    if version > FORMAT_VERSION {
        return Err(format!("This game is in format {version}, which this version of GameTable cannot read."));
    }
    let JsonValue::Object(source) = manifest else { return Ok(manifest) };
    let typed_fields = typed_fields_of(&JsonValue::Object(source.clone()));
    let mut game = JsonObject::new();
    for (key, value) in source.iter() {
        match (key.as_str(), value) {
            ("formatVersion", _) => {}
            ("sets", JsonValue::Array(index)) => {
                let mut sets = Vec::with_capacity(index.len());
                for entry in index {
                    let JsonValue::Object(entry) = entry else {
                        sets.push(entry.clone());
                        continue;
                    };
                    let id = entry.get("id").and_then(JsonValue::as_str).unwrap_or_default();
                    let default_path = format!("{id}/{CARDS_FILE_NAME}");
                    let path = entry.get("file").and_then(JsonValue::as_str).unwrap_or(&default_path);
                    let mut set = entry.clone();
                    set.remove("file");
                    set.remove("cardCount");
                    let mut cards = read_cards(path, read_file)?;
                    restore_typed_values(&mut cards, &typed_fields);
                    set.insert("cards", cards);
                    sets.push(set.into());
                }
                game.insert("sets", JsonValue::Array(sets));
            }
            ("cardsFile", JsonValue::String(path)) => {
                let mut cards = read_cards(path, read_file)?;
                restore_typed_values(&mut cards, &typed_fields);
                game.insert("cards", cards);
            }
            ("scenarios", JsonValue::Array(index)) => {
                let mut scenarios = Vec::with_capacity(index.len());
                for entry in index {
                    let Some(path) = entry.get("file").and_then(JsonValue::as_str) else {
                        scenarios.push(entry.clone());
                        continue;
                    };
                    scenarios.push(read_json_file(path, read_file)?);
                }
                game.insert("scenarios", JsonValue::Array(scenarios));
            }
            _ => game.insert(key.as_str(), value.clone()),
        }
    }
    Ok(game.into())
}

/// The files a format 2 manifest points at (none for format 1), so a save can remove those that are
/// no longer wanted.
pub fn listed_files(manifest: &JsonValue) -> Vec<String> {
    if format_version(manifest) < FORMAT_VERSION {
        return Vec::new();
    }
    let mut paths = Vec::new();
    if let Some(path) = manifest.get("cardsFile").and_then(JsonValue::as_str) {
        paths.push(path.to_string());
    }
    for key in ["sets", "scenarios"] {
        for entry in manifest.get(key).and_then(JsonValue::as_array).into_iter().flatten() {
            if let Some(path) = entry.get("file").and_then(JsonValue::as_str) {
                paths.push(path.to_string());
            }
        }
    }
    paths
}

/// The declared fields whose values can be stored as numbers or flags, by key.
fn typed_fields_of(game: &JsonValue) -> HashMap<String, FieldKind> {
    game.get("fieldSchema")
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(|field| FieldDefinition::from_json(field).ok())
        .filter(|field| matches!(field.kind, FieldKind::Integer | FieldKind::Decimal | FieldKind::Flag))
        .map(|field| (field.key, field.kind))
        .collect()
}

/// The text of a number as the game keeps it: whole numbers without a decimal point.
fn number_text(number: f64) -> String {
    value_as_text(&JsonValue::Number(number)).unwrap_or_default()
}

/// Whether a number written to a file reads back as the very same number.
fn survives_the_file(number: f64) -> bool {
    json::encode_compact(&JsonValue::Number(number))
        .ok()
        .and_then(|text| json::decode(&text).ok())
        .and_then(|value| value.as_f64())
        == Some(number)
}

/// The number or flag a text stands for, only when writing that back gives exactly this text.
fn typed_value(text: &str, kind: FieldKind) -> Option<JsonValue> {
    match kind {
        FieldKind::Integer => {
            let number: i64 = text.parse().ok()?;
            let as_float = number as f64;
            (number.to_string() == text && number.unsigned_abs() < 10_u64.pow(13) && survives_the_file(as_float))
                .then_some(JsonValue::Number(as_float))
        }
        FieldKind::Decimal => {
            let number: f64 = text.parse().ok()?;
            (number.is_finite() && number_text(number) == text && survives_the_file(number))
                .then_some(JsonValue::Number(number))
        }
        FieldKind::Flag => match text {
            "true" => Some(JsonValue::Bool(true)),
            "false" => Some(JsonValue::Bool(false)),
            _ => None,
        },
        _ => None,
    }
}

/// Rewrites the extra data of each card in a list (a JSON array), turning the values of declared typed
/// fields with `convert` (which returns `None` to leave a value as it is).
fn convert_extra_values(
    cards: &mut JsonValue,
    typed_fields: &HashMap<String, FieldKind>,
    convert: &dyn Fn(&JsonValue, FieldKind) -> Option<JsonValue>,
) {
    if typed_fields.is_empty() {
        return;
    }
    let JsonValue::Array(cards) = cards else { return };
    for card in cards {
        let Some(JsonValue::Object(extra)) = card.as_object_mut().and_then(|card| card.get_mut("extraFields")) else {
            continue;
        };
        let mut converted = JsonObject::new();
        for (key, value) in extra.iter() {
            let new_value = typed_fields.get(key).and_then(|kind| convert(value, *kind));
            converted.insert(key.as_str(), new_value.unwrap_or_else(|| value.clone()));
        }
        *extra = converted;
    }
}

/// Writing: the text of a typed field's value becomes a number or flag where that is exact.
fn store_typed_values(cards: &mut JsonValue, typed_fields: &HashMap<String, FieldKind>) {
    convert_extra_values(cards, typed_fields, &|value, kind| typed_value(value.as_str()?, kind));
}

/// Reading: a number or flag in a typed field's value goes back to the text the game keeps.
fn restore_typed_values(cards: &mut JsonValue, typed_fields: &HashMap<String, FieldKind>) {
    convert_extra_values(cards, typed_fields, &|value, _| match value {
        JsonValue::Number(number) => Some(JsonValue::String(number_text(*number))),
        JsonValue::Bool(flag) => Some(JsonValue::String(flag.to_string())),
        _ => None,
    });
}

fn read_cards(path: &str, read_file: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Result<JsonValue, String> {
    match read_json_file(path, read_file)? {
        JsonValue::Object(mut file) => file
            .remove("cards")
            .filter(|cards| cards.as_array().is_some())
            .ok_or_else(|| format!("{path}: no list of cards")),
        // A bare list of cards is read as well.
        cards @ JsonValue::Array(_) => Ok(cards),
        _ => Err(format!("{path}: expected a list of cards")),
    }
}

fn read_json_file(path: &str, read_file: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Result<JsonValue, String> {
    if !is_safe_relative_path(path) {
        return Err(format!("The game lists a file outside its folder: {path}"));
    }
    let bytes = read_file(path).map_err(|error| format!("{path}: {error}"))?;
    json::decode_bytes(&bytes).map_err(|error| format!("{path}: {error}"))
}

/// Chooses file and folder names for ids, keeping every name usable on Windows and unique when case is
/// ignored.
#[derive(Default)]
struct FileNames {
    folders: std::collections::HashSet<String>,
    scenario_stems: std::collections::HashSet<String>,
}

impl FileNames {
    fn folder_for(&mut self, set_id: &str) -> String {
        unique_name(&mut self.folders, set_id, "set")
    }

    fn scenario_file_stem_for(&mut self, scenario_id: &str) -> String {
        unique_name(&mut self.scenario_stems, scenario_id, "scenario")
    }
}

fn unique_name(taken: &mut std::collections::HashSet<String>, id: &str, fallback: &str) -> String {
    let cleaned: String = id
        .trim()
        .chars()
        .map(|character| if "<>:\"/\\|?*".contains(character) || character.is_control() { '_' } else { character })
        .collect();
    // A leading or trailing dot or a name of only dots is not a usable folder name on Windows.
    let cleaned = cleaned.trim_matches('.').to_string();
    let base = if cleaned.is_empty() { fallback.to_string() } else { cleaned };
    let mut name = base.clone();
    let mut copy = 2;
    while !taken.insert(name.to_lowercase()) {
        name = format!("{base}_{copy}");
        copy += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn game_with_sets() -> JsonValue {
        json::decode(
            r#"{"id":"g","name":"G","sets":[
                {"id":"a","name":"Alpha","cards":[{"id":"a1","cardTitle":"One"},{"id":"a2","cardTitle":"Two"}]},
                {"id":"b","name":"Beta","cards":[]}],
              "zones":[{"id":"z"}],
              "hasScenarios":true,
              "scenarios":[{"id":"s1","name":"First","zones":[]},{"id":"S1","name":"Second"}]}"#,
        )
        .unwrap()
    }

    fn reader(split: &SplitGame) -> impl FnMut(&str) -> Result<Vec<u8>, String> + use<> {
        let files: HashMap<String, Vec<u8>> = split
            .files
            .iter()
            .map(|file| (file.path.clone(), json::encode_indented(&file.contents).unwrap().into_bytes()))
            .collect();
        move |path| files.get(path).cloned().ok_or_else(|| "missing".to_string())
    }

    #[test]
    fn a_game_with_sets_and_scenarios_is_cut_and_put_back_exactly() {
        let game = game_with_sets();
        let split = split_game(&game);
        let paths: Vec<&str> = split.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(
            paths,
            ["gamedef.json", "a/cards.json", "b/cards.json", "_scenarios/s1.json", "_scenarios/S1_2.json"]
        );
        let manifest = &split.files[0].contents;
        assert_eq!(format_version(manifest), 2);
        assert!(!json::encode_compact(manifest).unwrap().contains("a1"), "the manifest holds no cards");
        let alpha = &manifest.get("sets").unwrap().as_array().unwrap()[0];
        assert_eq!(alpha.get("cardCount").and_then(JsonValue::as_f64), Some(2.0));
        assert_eq!(alpha.get("file").and_then(JsonValue::as_str), Some("a/cards.json"));

        let mut read = reader(&split);
        let rebuilt = assemble_game(manifest.clone(), &mut read).unwrap();
        assert_eq!(rebuilt, game);
        assert_eq!(json::encode_indented(&rebuilt).unwrap(), json::encode_indented(&game).unwrap());
    }

    #[test]
    fn a_game_without_sets_keeps_its_cards_in_one_file() {
        let game =
            json::decode(r#"{"id":"g","name":"G","cards":[{"id":"c","cardTitle":"C"}],"usesTokens":true}"#).unwrap();
        let split = split_game(&game);
        assert_eq!(split.files.len(), 2);
        assert_eq!(split.files[1].path, "cards.json");
        assert_eq!(assemble_game(split.files[0].contents.clone(), &mut reader(&split)).unwrap(), game);
        assert_eq!(listed_files(&split.files[0].contents), ["cards.json"]);
    }

    #[test]
    fn a_format_1_file_is_returned_unchanged_and_a_newer_one_is_refused() {
        let game = game_with_sets();
        let mut read_nothing = |_: &str| -> Result<Vec<u8>, String> { Err("no files".to_string()) };
        assert_eq!(assemble_game(game.clone(), &mut read_nothing).unwrap(), game);
        assert!(listed_files(&game).is_empty());
        let future = json::decode(r#"{"formatVersion":3,"id":"g","name":"G"}"#).unwrap();
        assert!(assemble_game(future, &mut read_nothing).unwrap_err().contains("format 3"));
    }

    #[test]
    fn a_missing_or_misplaced_file_is_named_in_the_error() {
        let split = split_game(&game_with_sets());
        let mut read_nothing = |_: &str| -> Result<Vec<u8>, String> { Err("no such file".to_string()) };
        let error = assemble_game(split.files[0].contents.clone(), &mut read_nothing).unwrap_err();
        assert!(error.starts_with("a/cards.json:"), "{error}");

        let escaping = json::decode(
            r#"{"formatVersion":2,"id":"g","name":"G","sets":[{"id":"a","name":"A","file":"../x/cards.json"}]}"#,
        )
        .unwrap();
        let error = assemble_game(escaping, &mut read_nothing).unwrap_err();
        assert!(error.contains("outside its folder"), "{error}");
        for bad in ["", "/etc/x", "a\\b.json", "C:/x.json", "a//b.json", "./x.json", "a/../b.json"] {
            assert!(!is_safe_relative_path(bad), "{bad}");
        }
        assert!(is_safe_relative_path("set 1/cards.json"));
    }

    #[test]
    fn typed_values_are_stored_as_numbers_and_flags_only_when_the_text_comes_back_exactly() {
        let game = json::decode(
            r#"{"id":"g","name":"G",
              "fieldSchema":[{"key":"cost","label":"Cost","kind":"integer"},{"key":"power","label":"Power","kind":"decimal"},
                             {"key":"unique","label":"Unique","kind":"flag"},{"key":"note","label":"Note"}],
              "cards":[
                {"id":"a","cardTitle":"A","extraFields":{"cost":"3","power":"1.5","unique":"true","note":"7"}},
                {"id":"b","cardTitle":"B","extraFields":{"cost":"007","power":"3.0","unique":"yes","note":"x"}},
                {"id":"c","cardTitle":"C","extraFields":{"cost":"12/15","power":"2","unique":"false","other":"4"}},
                {"id":"d","cardTitle":"D","extraFields":{"cost":" 4","power":"-0.25","unique":"TRUE"}}]}"#,
        )
        .unwrap();
        let split = split_game(&game);
        let cards = split.files[1].contents.get("cards").unwrap().as_array().unwrap();
        let extra = |index: usize, key: &str| cards[index].get("extraFields").unwrap().get(key).unwrap().clone();
        assert_eq!(extra(0, "cost"), JsonValue::Number(3.0));
        assert_eq!(extra(0, "power"), JsonValue::Number(1.5));
        assert_eq!(extra(0, "unique"), JsonValue::Bool(true));
        assert_eq!(extra(0, "note"), JsonValue::String("7".into()), "a text field stays text");
        assert_eq!(extra(1, "cost"), JsonValue::String("007".into()), "leading zeros would be lost");
        assert_eq!(extra(1, "power"), JsonValue::String("3.0".into()));
        assert_eq!(extra(1, "unique"), JsonValue::String("yes".into()));
        assert_eq!(extra(2, "cost"), JsonValue::String("12/15".into()));
        assert_eq!(extra(2, "power"), JsonValue::Number(2.0));
        assert_eq!(extra(2, "unique"), JsonValue::Bool(false));
        assert_eq!(extra(2, "other"), JsonValue::String("4".into()), "an undeclared key stays text");
        assert_eq!(extra(3, "cost"), JsonValue::String(" 4".into()));
        assert_eq!(extra(3, "power"), JsonValue::Number(-0.25));
        assert_eq!(extra(3, "unique"), JsonValue::String("TRUE".into()));
        let text = json::encode_indented(&split.files[1].contents).unwrap();
        assert!(text.contains("\"cost\": 3,") && !text.contains("\"cost\": \"3\""), "{text}");

        // Read back, every value is the text it was.
        let rebuilt = assemble_game(split.files[0].contents.clone(), &mut reader(&split)).unwrap();
        assert_eq!(rebuilt, game);
    }

    #[test]
    fn numbers_in_a_hand_written_file_read_as_text_for_declared_fields_only() {
        let manifest = json::decode(
            r#"{"formatVersion":2,"id":"g","name":"G","fieldSchema":[{"key":"cost","label":"Cost","kind":"integer"}],"cardsFile":"cards.json"}"#,
        )
        .unwrap();
        let mut read = |_: &str| -> Result<Vec<u8>, String> {
            Ok(br#"{"cards":[{"id":"a","cardTitle":"A","extraFields":{"cost":3,"other":4}}]}"#.to_vec())
        };
        let game = assemble_game(manifest, &mut read).unwrap();
        let extra = game.get("cards").unwrap().as_array().unwrap()[0].get("extraFields").unwrap().clone();
        assert_eq!(extra.get("cost"), Some(&JsonValue::String("3".into())));
        assert_eq!(extra.get("other"), Some(&JsonValue::Number(4.0)), "undeclared keys are left as written");
    }

    #[test]
    fn odd_ids_become_usable_unique_names() {
        let game = json::decode(
            r#"{"id":"g","name":"G","sets":[
                {"id":"a/b","name":"x","cards":[]},{"id":"A_B","name":"y","cards":[]},
                {"id":"..","name":"z","cards":[]},{"id":"A:B","name":"w","cards":[]}]}"#,
        )
        .unwrap();
        let split = split_game(&game);
        let paths: Vec<&str> = split.files.iter().skip(1).map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["a_b/cards.json", "A_B_2/cards.json", "set/cards.json", "A_B_3/cards.json"]);
        assert_eq!(assemble_game(split.files[0].contents.clone(), &mut reader(&split)).unwrap(), game);
    }
}
