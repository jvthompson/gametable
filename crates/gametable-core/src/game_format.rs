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
//! The manifest says `"formatVersion": 2`; a file without that is format 1 and is still read. The cut is
//! made on the game's JSON (the same JSON that goes over the wire and into autosave drafts), so putting the
//! pieces back together gives exactly the single-document JSON, and the rest of the program never sees the
//! difference. This module has no file access: callers pass in a function that reads one file.

use crate::json::{self, JsonObject, JsonValue};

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
                    let cards = entry.remove("cards").unwrap_or_else(|| JsonValue::Array(Vec::new()));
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
                files.push(GameFile {
                    path: CARDS_FILE_NAME.to_string(),
                    contents: JsonObject::new().with("cards", cards.clone()).into(),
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
                    set.insert("cards", read_cards(path, read_file)?);
                    sets.push(set.into());
                }
                game.insert("sets", JsonValue::Array(sets));
            }
            ("cardsFile", JsonValue::String(path)) => game.insert("cards", read_cards(path, read_file)?),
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
