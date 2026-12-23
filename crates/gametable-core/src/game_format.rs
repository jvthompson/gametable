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
//! A card's tags are written as numbers: each tag of a tag group has an id in the manifest (`tagIds`, beside the
//! group's `tags`), and a card lists the ids of its tags instead of `"Group|Tag"` text. Renaming a group or
//! reordering tags therefore changes only the manifest, never the card files. Ids are remembered from the
//! manifest that was on disk before, matched by the group's id and the tag's name.
//!
//! The manifest says `"formatVersion": 2`; a file without that is format 1 and is still read. The cut is
//! made on the game's JSON (the same JSON that goes over the wire and into autosave drafts), so putting the
//! pieces back together gives exactly the single-document JSON, and the rest of the program never sees the
//! difference. This module has no file access: callers pass in a function that reads one file.

use std::collections::{HashMap, HashSet};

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

/// Cuts a game's single-document JSON (what `GameDefinition::to_json` makes) into format 2 files, with
/// every tag given a new id.
pub fn split_game(game: &JsonValue) -> SplitGame {
    split_game_after(game, None)
}

/// Like [`split_game`], keeping the tag ids of `previous_manifest` (the manifest this game was last saved
/// with) for the tags that are still there.
pub fn split_game_after(game: &JsonValue, previous_manifest: Option<&JsonValue>) -> SplitGame {
    let Some(source) = game.as_object() else {
        return SplitGame { files: vec![GameFile { path: MANIFEST_FILE_NAME.to_string(), contents: game.clone() }] };
    };
    let mut manifest = JsonObject::new().with("formatVersion", FORMAT_VERSION);
    let mut files = Vec::new();
    let mut names = FileNames::default();
    let typed_fields = typed_fields_of(game);
    let tag_ids = TagIds::for_game(game, previous_manifest);
    for (key, value) in source.iter() {
        match (key.as_str(), value) {
            ("tagGroups", JsonValue::Array(groups)) => {
                manifest.insert("tagGroups", JsonValue::Array(tag_ids.write_into_groups(groups)));
            }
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
                    tag_ids.store_in_cards(&mut cards);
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
                tag_ids.store_in_cards(&mut cards);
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
    let manifest = JsonValue::Object(source.clone());
    let typed_fields = typed_fields_of(&manifest);
    let tag_texts = tag_texts_of(&manifest);
    let mut game = JsonObject::new();
    for (key, value) in source.iter() {
        match (key.as_str(), value) {
            ("formatVersion", _) => {}
            ("tagGroups", JsonValue::Array(groups)) => {
                game.insert("tagGroups", JsonValue::Array(without_tag_ids(groups)))
            }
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
                    restore_tag_ids(&mut cards, &tag_texts).map_err(|error| format!("{path}: {error}"))?;
                    set.insert("cards", cards);
                    sets.push(set.into());
                }
                game.insert("sets", JsonValue::Array(sets));
            }
            ("cardsFile", JsonValue::String(path)) => {
                let mut cards = read_cards(path, read_file)?;
                restore_typed_values(&mut cards, &typed_fields);
                restore_tag_ids(&mut cards, &tag_texts).map_err(|error| format!("{path}: {error}"))?;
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

/// The ids of a game's tags: for each tag group, one id per tag in the group's `tags`.
struct TagIds {
    /// By position in the game's `tagGroups`; each list is parallel to the group's `tags`.
    ids_by_group: Vec<Vec<u64>>,
    /// A card's `"Group|Tag"` text to the id of the first tag with that group name and tag name.
    by_text: HashMap<String, u64>,
}

fn text_list(value: Option<&JsonValue>) -> Vec<String> {
    value
        .and_then(JsonValue::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect()
}

impl TagIds {
    fn for_game(game: &JsonValue, previous_manifest: Option<&JsonValue>) -> TagIds {
        // What the last save called each tag, by the group's id and the tag's name.
        let mut remembered: HashMap<(String, String), u64> = HashMap::new();
        let mut highest = 0;
        if let Some(previous) = previous_manifest.filter(|previous| format_version(previous) >= FORMAT_VERSION) {
            for group in previous.get("tagGroups").and_then(JsonValue::as_array).into_iter().flatten() {
                let group_id = group.get("id").and_then(JsonValue::as_str).unwrap_or_default().to_string();
                let ids: Vec<u64> = group
                    .get("tagIds")
                    .and_then(JsonValue::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| id.as_f64().filter(|id| id.fract() == 0.0 && *id >= 0.0).map(|id| id as u64))
                    .collect();
                for (tag, id) in text_list(group.get("tags")).into_iter().zip(ids) {
                    highest = highest.max(id);
                    remembered.entry((group_id.clone(), tag)).or_insert(id);
                }
            }
        }
        let mut used = HashSet::new();
        let mut next = highest + 1;
        let mut ids_by_group = Vec::new();
        let mut by_text = HashMap::new();
        for group in game.get("tagGroups").and_then(JsonValue::as_array).into_iter().flatten() {
            let group_id = group.get("id").and_then(JsonValue::as_str).unwrap_or_default().to_string();
            let group_name = group.get("name").and_then(JsonValue::as_str).unwrap_or_default();
            let mut ids = Vec::new();
            for tag in text_list(group.get("tags")) {
                let remembered_id = remembered.get(&(group_id.clone(), tag.clone())).copied();
                let id = match remembered_id.filter(|id| !used.contains(id)) {
                    Some(id) => id,
                    None => {
                        while used.contains(&next) {
                            next += 1;
                        }
                        next
                    }
                };
                used.insert(id);
                by_text.entry(format!("{group_name}|{tag}")).or_insert(id);
                ids.push(id);
            }
            ids_by_group.push(ids);
        }
        TagIds { ids_by_group, by_text }
    }

    /// The tag groups as the manifest keeps them: each with its `tagIds`.
    fn write_into_groups(&self, groups: &[JsonValue]) -> Vec<JsonValue> {
        groups
            .iter()
            .zip(&self.ids_by_group)
            .map(|(group, ids)| {
                let JsonValue::Object(object) = group else { return group.clone() };
                let mut object = object.clone();
                if !ids.is_empty() {
                    object.insert(
                        "tagIds",
                        JsonValue::Array(ids.iter().map(|id| JsonValue::Number(*id as f64)).collect()),
                    );
                }
                object.into()
            })
            .collect()
    }

    /// Replaces each `"Group|Tag"` entry of the cards' `types` with the tag's id. An entry that is not a
    /// tag of any group (a bare legacy name, say) stays as it is.
    fn store_in_cards(&self, cards: &mut JsonValue) {
        let JsonValue::Array(cards) = cards else { return };
        for card in cards {
            let Some(JsonValue::Array(types)) = card.as_object_mut().and_then(|card| card.get_mut("types")) else {
                continue;
            };
            for entry in types.iter_mut() {
                let id = entry.as_str().and_then(|text| self.by_text.get(text));
                if let Some(id) = id {
                    *entry = JsonValue::Number(*id as f64);
                }
            }
        }
    }
}

/// Each tag id of a manifest's groups, with the `"Group|Tag"` text it stands for.
fn tag_texts_of(manifest: &JsonValue) -> HashMap<u64, String> {
    let mut texts = HashMap::new();
    for group in manifest.get("tagGroups").and_then(JsonValue::as_array).into_iter().flatten() {
        let name = group.get("name").and_then(JsonValue::as_str).unwrap_or_default();
        let ids = group.get("tagIds").and_then(JsonValue::as_array).into_iter().flatten();
        for (tag, id) in text_list(group.get("tags")).into_iter().zip(ids) {
            if let Some(id) = id.as_f64().filter(|id| id.fract() == 0.0 && *id >= 0.0) {
                texts.entry(id as u64).or_insert_with(|| format!("{name}|{tag}"));
            }
        }
    }
    texts
}

/// The groups without their `tagIds`, as the single-document form has them.
fn without_tag_ids(groups: &[JsonValue]) -> Vec<JsonValue> {
    groups
        .iter()
        .map(|group| {
            let JsonValue::Object(object) = group else { return group.clone() };
            let mut object = object.clone();
            object.remove("tagIds");
            object.into()
        })
        .collect()
}

/// Replaces each tag id in the cards' `types` with its `"Group|Tag"` text.
fn restore_tag_ids(cards: &mut JsonValue, texts: &HashMap<u64, String>) -> Result<(), String> {
    let JsonValue::Array(cards) = cards else { return Ok(()) };
    for card in cards {
        let Some(JsonValue::Array(types)) = card.as_object_mut().and_then(|card| card.get_mut("types")) else {
            continue;
        };
        for entry in types.iter_mut() {
            let JsonValue::Number(number) = entry else { continue };
            let text = (number.fract() == 0.0 && *number >= 0.0).then(|| texts.get(&(*number as u64))).flatten();
            match text {
                Some(text) => *entry = JsonValue::String(text.clone()),
                None => return Err(format!("a card has the tag {number}, which no tag group lists")),
            }
        }
    }
    Ok(())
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

    fn game_with_tags() -> JsonValue {
        json::decode(
            r#"{"id":"g","name":"G",
              "tagGroups":[{"id":"gr","name":"Rarity","tags":["Common","Rare"]},{"id":"gt","name":"Type","tags":["Hero","Rare"]}],
              "sets":[{"id":"s","name":"S","cards":[
                {"id":"a","cardTitle":"A","types":["Rarity|Rare","Type|Hero","Plain","Rarity|Gone"]},
                {"id":"b","cardTitle":"B","types":["Type|Rare","Rarity|Common"]}]}]}"#,
        )
        .unwrap()
    }

    fn card_types(split: &SplitGame, card: usize) -> Vec<JsonValue> {
        let cards = split.files[1].contents.get("cards").unwrap().as_array().unwrap();
        cards[card].get("types").unwrap().as_array().unwrap().clone()
    }

    #[test]
    fn tags_are_written_as_ids_and_come_back_as_the_same_text() {
        let game = game_with_tags();
        let split = split_game(&game);
        let manifest = &split.files[0].contents;
        let groups = manifest.get("tagGroups").unwrap().as_array().unwrap();
        let ids = |group: usize| -> Vec<f64> {
            groups[group].get("tagIds").unwrap().as_array().unwrap().iter().filter_map(JsonValue::as_f64).collect()
        };
        assert_eq!(ids(0), [1.0, 2.0]);
        assert_eq!(ids(1), [3.0, 4.0], "the same tag name in another group is another tag");
        // Rarity|Rare is 2, Type|Hero is 3; text that is no tag stays text.
        assert_eq!(
            card_types(&split, 0),
            [JsonValue::Number(2.0), JsonValue::Number(3.0), "Plain".into(), "Rarity|Gone".into()]
        );
        assert_eq!(card_types(&split, 1), [JsonValue::Number(4.0), JsonValue::Number(1.0)]);

        let rebuilt = assemble_game(manifest.clone(), &mut reader(&split)).unwrap();
        assert_eq!(rebuilt, game, "no ids are left in the single-document form");
    }

    #[test]
    fn renaming_a_group_and_reordering_tags_change_only_the_manifest() {
        let game = game_with_tags();
        let first = split_game(&game);

        let mut edited = json::encode_compact(&game).unwrap();
        edited = edited
            .replace(r#""name":"Rarity""#, r#""name":"Scarcity""#)
            .replace(r#""Rarity|Rare""#, r#""Scarcity|Rare""#)
            .replace(r#""Rarity|Common""#, r#""Scarcity|Common""#)
            .replace(r#""tags":["Common","Rare"]"#, r#""tags":["Rare","Common"]"#);
        let edited = json::decode(&edited).unwrap();
        let second = split_game_after(&edited, Some(&first.files[0].contents));

        assert_ne!(first.files[0], second.files[0], "the manifest records the new name and order");
        assert_eq!(first.files[1], second.files[1], "the cards' file is untouched");
        let ids =
            second.files[0].contents.get("tagGroups").unwrap().as_array().unwrap()[0].get("tagIds").unwrap().clone();
        assert_eq!(ids, JsonValue::Array(vec![JsonValue::Number(2.0), JsonValue::Number(1.0)]));

        // A new tag gets an id nobody had; a removed tag's id is not reused for another tag.
        let with_new = json::decode(
            &json::encode_compact(&edited).unwrap().replace(r#""Hero","Rare"]"#, r#""Hero","Rare","Boss"]"#),
        )
        .unwrap();
        let third = split_game_after(&with_new, Some(&second.files[0].contents));
        let type_ids =
            third.files[0].contents.get("tagGroups").unwrap().as_array().unwrap()[1].get("tagIds").unwrap().clone();
        assert_eq!(type_ids, JsonValue::Array(vec![3.0, 4.0, 5.0].into_iter().map(JsonValue::Number).collect()));
        assert_eq!(assemble_game(third.files[0].contents.clone(), &mut reader(&third)).unwrap(), with_new);
    }

    #[test]
    fn an_unknown_tag_id_is_named_in_the_error_and_older_format_2_files_still_read() {
        let game = game_with_tags();
        let mut split = split_game(&game);
        let broken = json::encode_compact(&split.files[1].contents).unwrap().replace("2,3,", "9,3,");
        split.files[1].contents = json::decode(&broken).unwrap();
        let error = assemble_game(split.files[0].contents.clone(), &mut reader(&split)).unwrap_err();
        assert!(error.starts_with("s/cards.json:") && error.contains("tag 9"), "{error}");

        // A manifest from before tags had ids lists text in the cards, which is read as it is.
        let older = json::decode(&json::encode_compact(&game).unwrap()).unwrap();
        let mut older_split = split_game(&older);
        older_split.files[0].contents = json::decode(
            &json::encode_compact(&older_split.files[0].contents)
                .unwrap()
                .replace(r#","tagIds":[1,2]"#, "")
                .replace(r#","tagIds":[3,4]"#, ""),
        )
        .unwrap();
        older_split.files[1].contents =
            json::decode(&json::encode_compact(&game.get("sets").unwrap().as_array().unwrap()[0]).unwrap()).unwrap();
        let rebuilt = assemble_game(older_split.files[0].contents.clone(), &mut reader(&older_split)).unwrap();
        assert_eq!(rebuilt, game);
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
