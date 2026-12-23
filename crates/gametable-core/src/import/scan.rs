//! Reading a source JSON file for the importer: finding where its list of cards is, flattening each card
//! into named values, and summarising every value (what kinds it holds, how many distinct values,
//! a few samples) so a designer can map them onto card data.
//!
//! A *path* names a value inside a record: `name`, `image_uris.large` (a nested object), or `^code` (a
//! value on the list item that holds this record, such as the set a card sits in; `^^` is one level further out).

use std::collections::{HashMap, HashSet};

use crate::json::{JsonObject, JsonValue, decode};

/// How many distinct values per field are counted before counting stops (the summary says "many").
const DISTINCT_COUNT_LIMIT: usize = 500;
/// How many sample values each field summary keeps.
const SAMPLE_COUNT: usize = 5;
/// How deep nested objects are searched for lists of records.
const SEARCH_DEPTH: usize = 4;

/// Reads a source file's text: one JSON document, or JSON Lines (one value per line, read as a list).
pub fn parse_source(text: &str) -> Result<JsonValue, String> {
    let whole_error = match decode(text) {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match decode(line) {
            Ok(value) => lines.push(value),
            // Not JSON Lines either: the whole-document error is the useful one.
            Err(_) if index == 0 || lines.is_empty() => return Err(whole_error.to_string()),
            Err(error) => return Err(format!("Line {}: {error}", index + 1)),
        }
    }
    if lines.is_empty() { Err(whole_error.to_string()) } else { Ok(JsonValue::Array(lines)) }
}

/// A list of records found in a source: where it is and how many records it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordList {
    /// Keys from the top, joined with `.`; empty when the file itself is the list.
    pub path: String,
    pub count: usize,
}

/// Every list of objects in the source, the biggest first (the likely list of cards).
pub fn find_record_lists(root: &JsonValue) -> Vec<RecordList> {
    let mut found = Vec::new();
    match root {
        JsonValue::Array(items) => {
            let objects: Vec<&JsonObject> = items.iter().filter_map(JsonValue::as_object).collect();
            if !objects.is_empty() {
                found.push(RecordList { path: String::new(), count: objects.len() });
                search_children(&objects, "", 0, &mut found);
            }
        }
        JsonValue::Object(object) if is_table_of_records(object) => {
            let members = collection_members(object);
            found.push(RecordList { path: String::new(), count: members.len() });
            search_children(&members, "", 0, &mut found);
        }
        JsonValue::Object(object) => search_children(&[object], "", 0, &mut found),
        _ => {}
    }
    found.sort_by(|first, second| second.count.cmp(&first.count).then_with(|| first.path.cmp(&second.path)));
    found
}

fn search_children(objects: &[&JsonObject], path: &str, depth: usize, found: &mut Vec<RecordList>) {
    if depth >= SEARCH_DEPTH {
        return;
    }
    let mut keys: Vec<&String> = Vec::new();
    for object in objects {
        for key in object.keys() {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    for key in keys {
        let child_path = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
        let mut list_items: Vec<&JsonObject> = Vec::new();
        let mut nested_objects: Vec<&JsonObject> = Vec::new();
        for value in objects.iter().filter_map(|object| object.get(key)) {
            match value {
                JsonValue::Array(items) => list_items.extend(items.iter().filter_map(JsonValue::as_object)),
                JsonValue::Object(object) if is_collection(object) => list_items.extend(collection_members(object)),
                JsonValue::Object(object) => nested_objects.push(object),
                _ => {}
            }
        }
        if !list_items.is_empty() {
            found.push(RecordList { path: child_path.clone(), count: list_items.len() });
            search_children(&list_items, &child_path, depth + 1, found);
        }
        if !nested_objects.is_empty() {
            search_children(&nested_objects, &child_path, depth + 1, found);
        }
    }
}

/// Whether an object is a table of records keyed by id (`{"TW-1": {...}, "TW-2": {...}}`): at least two
/// entries, every one of them an object. A card's own nested objects (`{"en": "...", "es": "..."}`) are not.
fn is_collection(object: &JsonObject) -> bool {
    object.len() >= 2 && object.iter().all(|(_, value)| matches!(value, JsonValue::Object(_)))
}

/// A whole file that is a table of records: every entry an object (a file with one set is still a table of sets).
fn is_table_of_records(object: &JsonObject) -> bool {
    !object.is_empty() && object.iter().all(|(_, value)| matches!(value, JsonValue::Object(_)))
}

fn collection_members(object: &JsonObject) -> Vec<&JsonObject> {
    object.iter().filter_map(|(_, value)| value.as_object()).collect()
}

/// One record with every value flattened to a path. Lists of plain values stay lists; lists of objects
/// are left out (they are not a card's own value).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    pub values: HashMap<String, JsonValue>,
    /// The paths in the order the source lists them.
    pub order: Vec<String>,
}

impl Record {
    pub fn insert(&mut self, path: String, value: JsonValue) {
        if self.values.insert(path.clone(), value).is_none() {
            self.order.push(path);
        }
    }

    pub fn get(&self, path: &str) -> Option<&JsonValue> {
        self.values.get(path)
    }

    /// The value at `path` as one piece of text (a list is its items joined with ", ").
    pub fn text(&self, path: &str) -> Option<String> {
        self.get(path).and_then(value_text)
    }
}

/// A plain value as text: strings as they are, whole numbers without a decimal point, booleans as
/// `true`/`false`, a list as its items joined with ", ". Objects and nulls have no text.
pub fn value_text(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => Some(text.clone()),
        JsonValue::Number(number) => Some(number_text(*number)),
        JsonValue::Bool(flag) => Some(flag.to_string()),
        JsonValue::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(value_text).collect();
            Some(parts.join(", "))
        }
        JsonValue::Null | JsonValue::Object(_) => None,
    }
}

fn number_text(number: f64) -> String {
    if number.fract() == 0.0 && number.abs() < 1e15 { format!("{number:.0}") } else { number.to_string() }
}

/// The records at `path` (see [`RecordList`]), each flattened, with the values of the list items that
/// hold it (a set's name and code, say) added as `^name`, `^code`.
pub fn extract_records(root: &JsonValue, path: &str) -> Vec<Record> {
    let keys: Vec<&str> = if path.is_empty() { Vec::new() } else { path.split('.').collect() };
    let mut records = Vec::new();
    let roots: Vec<&JsonObject> = match root {
        JsonValue::Array(items) => items.iter().filter_map(JsonValue::as_object).collect(),
        JsonValue::Object(object) if is_table_of_records(object) => collection_members(object),
        JsonValue::Object(object) => vec![object],
        _ => Vec::new(),
    };
    if keys.is_empty() {
        for object in roots {
            records.push(flatten(object, &[]));
        }
        return records;
    }
    let root_is_list = match root {
        JsonValue::Array(_) => true,
        JsonValue::Object(object) => is_table_of_records(object),
        _ => false,
    };
    // When the file is a list but the path names keys, each item of the list is a holder.
    for object in roots {
        let ancestors: Vec<&JsonObject> = if root_is_list { vec![object] } else { Vec::new() };
        descend(object, &keys, &ancestors, &mut records);
    }
    records
}

fn descend(object: &JsonObject, keys: &[&str], ancestors: &[&JsonObject], records: &mut Vec<Record>) {
    let Some((key, rest)) = keys.split_first() else { return };
    let Some(value) = object.get(key) else { return };
    let mut holders: Vec<&JsonObject> = ancestors.to_vec();
    if !ancestors.iter().any(|holder| std::ptr::eq(*holder, object)) {
        holders.push(object);
    }
    let children: Vec<&JsonObject> = match value {
        JsonValue::Array(items) => items.iter().filter_map(JsonValue::as_object).collect(),
        JsonValue::Object(child) if is_collection(child) => collection_members(child),
        JsonValue::Object(child) => vec![child],
        _ => Vec::new(),
    };
    for child in children {
        if rest.is_empty() {
            // The nearest holder first: `^` is its parent, `^^` the one before.
            let outer_first: Vec<&JsonObject> = holders.iter().rev().copied().collect();
            records.push(flatten(child, &outer_first));
        } else {
            descend(child, rest, &holders, records);
        }
    }
}

/// `object` flattened, plus each holder's plain values under `^`, `^^`, ... (nearest holder first).
fn flatten(object: &JsonObject, holders: &[&JsonObject]) -> Record {
    let mut record = Record::default();
    flatten_into(&mut record, "", object);
    for (depth, holder) in holders.iter().enumerate() {
        flatten_into(&mut record, &"^".repeat(depth + 1), holder);
    }
    record
}

fn flatten_into(record: &mut Record, prefix: &str, object: &JsonObject) {
    for (key, value) in object.iter() {
        let path = format!("{prefix}{key}");
        match value {
            // A table of records inside a record (a set's cards) is not one of its values.
            JsonValue::Object(inner) if is_collection(inner) => {}
            JsonValue::Object(inner) => flatten_into(record, &format!("{path}."), inner),
            JsonValue::Array(items) => {
                if items.iter().all(|item| !matches!(item, JsonValue::Object(_) | JsonValue::Array(_))) {
                    record.insert(path, value.clone());
                } else {
                    flatten_list_of_objects(record, &path, items);
                }
            }
            JsonValue::Null => {}
            _ => record.insert(path, value.clone()),
        }
    }
}

/// A list of objects (`subtypes: [{"name": "A"}, {"name": "B"}]`) offers each key as a list of that key's values
/// from every item, under the path `subtypes[].name`.
fn flatten_list_of_objects(record: &mut Record, path: &str, items: &[JsonValue]) {
    let mut keys: Vec<&String> = Vec::new();
    for item in items.iter().filter_map(JsonValue::as_object) {
        for key in item.keys() {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    for key in keys {
        let values: Vec<JsonValue> = items
            .iter()
            .filter_map(JsonValue::as_object)
            .filter_map(|item| item.get(key))
            .filter(|value| matches!(value, JsonValue::String(_) | JsonValue::Number(_) | JsonValue::Bool(_)))
            .cloned()
            .collect();
        if !values.is_empty() {
            record.insert(format!("{path}[].{key}"), JsonValue::Array(values));
        }
    }
}

/// What kind of value a source field mostly holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Text,
    Number,
    Flag,
    List,
}

/// What a scan learned about one source field.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldSummary {
    pub path: String,
    pub kind: SourceKind,
    /// How many records have a value.
    pub present: usize,
    /// How many different values were seen (stops counting at the limit; see `distinct_is_capped`).
    pub distinct: usize,
    pub distinct_is_capped: bool,
    pub samples: Vec<String>,
}

/// Summaries of every field in `records`, in the order the fields first appear.
pub fn summarize_fields(records: &[Record]) -> Vec<FieldSummary> {
    struct Tally {
        kind_counts: [usize; 4],
        present: usize,
        distinct: HashSet<String>,
        capped: bool,
        samples: Vec<String>,
    }
    let mut order: Vec<String> = Vec::new();
    let mut tallies: HashMap<String, Tally> = HashMap::new();
    for record in records {
        for path in &record.order {
            let value = &record.values[path];
            let tally = tallies.entry(path.clone()).or_insert_with(|| {
                order.push(path.clone());
                Tally { kind_counts: [0; 4], present: 0, distinct: HashSet::new(), capped: false, samples: Vec::new() }
            });
            tally.present += 1;
            let kind_slot = match value {
                JsonValue::Number(_) => 1,
                JsonValue::Bool(_) => 2,
                JsonValue::Array(_) => 3,
                _ => 0,
            };
            tally.kind_counts[kind_slot] += 1;
            let Some(text) = value_text(value) else { continue };
            if tally.distinct.len() < DISTINCT_COUNT_LIMIT {
                if tally.distinct.insert(text.clone()) && tally.samples.len() < SAMPLE_COUNT {
                    tally.samples.push(text);
                }
            } else if !tally.distinct.contains(&text) {
                tally.capped = true;
            }
        }
    }
    order
        .into_iter()
        .map(|path| {
            let tally = &tallies[&path];
            let kinds = [SourceKind::Text, SourceKind::Number, SourceKind::Flag, SourceKind::List];
            let slot = (0..4).max_by_key(|slot| (tally.kind_counts[*slot], std::cmp::Reverse(*slot))).unwrap_or(0);
            FieldSummary {
                path,
                kind: kinds[slot],
                present: tally.present,
                distinct: tally.distinct.len(),
                distinct_is_capped: tally.capped,
                samples: tally.samples.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARDS: &str = r#"{
        "meta": {"version": 3},
        "cards": [
            {"code": "01001", "name": "Roland", "cost": 3, "traits": ["Agency", "Detective"], "unique": true,
             "image": {"large": "https://x/1.jpg"}, "tiers": [{"a": 1}]},
            {"code": "01002", "name": "Daisy", "cost": 2, "traits": ["Miskatonic"], "unique": false}
        ]
    }"#;

    #[test]
    fn json_and_json_lines_both_read_as_a_value() {
        assert!(matches!(parse_source(CARDS), Ok(JsonValue::Object(_))));
        let lines = "{\"a\": 1}\n\n{\"a\": 2}\n";
        match parse_source(lines) {
            Ok(JsonValue::Array(items)) => assert_eq!(items.len(), 2),
            other => panic!("expected a list, got {other:?}"),
        }
        assert!(parse_source("not json").is_err());
        assert!(parse_source("").is_err());
    }

    #[test]
    fn ndjson_from_an_api_reads_as_a_list_of_records() {
        // Windows line endings, a byte order mark, blank lines and a missing final newline.
        let text = "\u{feff}{\"id\": \"a\", \"name\": \"Alpha\"}\r\n\r\n{\"id\": \"b\", \"name\": \"Beta\"}\r\n{\"id\": \"c\", \"name\": \"Gamma\"}";
        let root = parse_source(text).unwrap();
        assert_eq!(find_record_lists(&root)[0], RecordList { path: String::new(), count: 3 });
        let records = extract_records(&root, "");
        assert_eq!(records.len(), 3);
        assert!(summarize_fields(&records).iter().any(|field| field.path == "name"));

        // A file holding a single record on one line is that one record.
        assert!(matches!(parse_source("{\"id\": \"a\"}\n"), Ok(JsonValue::Object(_))));

        // A broken line is named, so it can be found in a large file.
        let broken = "{\"id\": 1}\n{\"id\": 2}\n{\"id\": oops}\n";
        let error = parse_source(broken).unwrap_err();
        assert!(error.starts_with("Line 3:"), "{error}");
    }

    #[test]
    fn the_biggest_list_of_objects_is_found_first() {
        let root = parse_source(CARDS).unwrap();
        let lists = find_record_lists(&root);
        assert_eq!(lists[0], RecordList { path: "cards".to_string(), count: 2 });
        let top_level = parse_source("[{\"a\": 1}, {\"a\": 2}, {\"a\": 3}]").unwrap();
        assert_eq!(find_record_lists(&top_level)[0], RecordList { path: String::new(), count: 3 });
    }

    #[test]
    fn records_are_flattened_with_nested_objects_as_paths_and_lists_of_objects_left_out() {
        let root = parse_source(CARDS).unwrap();
        let records = extract_records(&root, "cards");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].text("name").as_deref(), Some("Roland"));
        assert_eq!(records[0].text("cost").as_deref(), Some("3"));
        assert_eq!(records[0].text("traits").as_deref(), Some("Agency, Detective"));
        assert_eq!(records[0].text("image.large").as_deref(), Some("https://x/1.jpg"));
        assert_eq!(records[0].text("unique").as_deref(), Some("true"));
        assert!(records[0].get("tiers").is_none());
        assert_eq!(records[0].text("tiers[].a").as_deref(), Some("1"), "a list of objects offers each key as a list");
    }

    #[test]
    fn cards_inside_sets_see_the_values_of_their_set() {
        let root = parse_source(
            r#"{"sets": [
                {"code": "CORE", "name": "Core Set", "cards": [{"id": "1", "name": "A"}, {"id": "2", "name": "B"}]},
                {"code": "DWL", "name": "Dunwich", "cards": [{"id": "3", "name": "C"}]}
            ]}"#,
        )
        .unwrap();
        let lists = find_record_lists(&root);
        assert!(lists.contains(&RecordList { path: "sets.cards".to_string(), count: 3 }));
        let records = extract_records(&root, "sets.cards");
        let sets: Vec<String> = records.iter().filter_map(|record| record.text("^code")).collect();
        assert_eq!(sets, ["CORE", "CORE", "DWL"]);
        assert_eq!(records[2].text("^name").as_deref(), Some("Dunwich"));
    }

    #[test]
    fn a_list_of_sets_as_the_whole_file_also_gives_its_cards_the_set_values() {
        let root = parse_source(r#"[{"code": "A", "cards": [{"n": "x"}]}]"#).unwrap();
        let records = extract_records(&root, "cards");
        assert_eq!(records[0].text("^code").as_deref(), Some("A"));
    }

    /// The shape of a card list keyed by id inside sets keyed by id, with values per language.
    const KEYED_SETS: &str = r#"{
        "TW": {"id": "TW", "name": {"en": "The Wizards", "es": "Los Magos"}, "imageBaseUrl": {"en": "https://cdn.test/en/tw/"},
               "cards": {
                   "TW-1": {"id": "TW-1", "set": "TW", "name": {"en": "Abductor", "es": "Secuestrador"}, "type": "Hazard", "attributes": {"prowess": "10"}, "image": "Abductor.jpg"},
                   "TW-2": {"id": "TW-2", "set": "TW", "name": {"en": "Adamant Helm"}, "type": "Resource", "attributes": {"mind": "2"}, "image": "Adamant Helm.jpg"}}},
        "BA": {"id": "BA", "name": {"en": "The Balrog"}, "imageBaseUrl": {"en": "https://cdn.test/en/ba/"},
               "cards": {"BA-1": {"id": "BA-1", "set": "BA", "name": {"en": "Bridge"}, "type": "Site", "image": "Bridge.jpg"},
                         "BA-2": {"id": "BA-2", "set": "BA", "name": {"en": "Durin's Bane"}, "type": "Hazard", "image": "Durin.jpg"}}}
    }"#;

    #[test]
    fn cards_kept_in_a_table_keyed_by_id_inside_sets_are_found_with_their_set_values() {
        let root = parse_source(KEYED_SETS).unwrap();
        let lists = find_record_lists(&root);
        assert_eq!(lists[0], RecordList { path: "cards".to_string(), count: 4 });
        assert!(
            lists.contains(&RecordList { path: String::new(), count: 2 }),
            "the sets themselves are a list too: {lists:?}"
        );
        let records = extract_records(&root, "cards");
        assert_eq!(records.len(), 4);
        assert_eq!(records[0].text("name.en").as_deref(), Some("Abductor"));
        assert_eq!(records[0].text("attributes.prowess").as_deref(), Some("10"));
        assert_eq!(records[0].text("^name.en").as_deref(), Some("The Wizards"));
        assert_eq!(records[0].text("^imageBaseUrl.en").as_deref(), Some("https://cdn.test/en/tw/"));
        assert_eq!(records[3].text("^name.en").as_deref(), Some("The Balrog"));
        assert!(records[0].get("^cards").is_none(), "a set's table of cards is not one of its values");
        let sets = extract_records(&root, "");
        assert_eq!(sets.len(), 2);
        assert_eq!(sets[0].text("name.en").as_deref(), Some("The Wizards"));
    }

    #[test]
    fn field_summaries_count_kinds_distinct_values_and_samples() {
        let root = parse_source(CARDS).unwrap();
        let summaries = summarize_fields(&extract_records(&root, "cards"));
        let find = |path: &str| summaries.iter().find(|summary| summary.path == path).unwrap();
        assert_eq!(find("cost").kind, SourceKind::Number);
        assert_eq!(find("cost").distinct, 2);
        assert_eq!(find("traits").kind, SourceKind::List);
        assert_eq!(find("unique").kind, SourceKind::Flag);
        assert_eq!(find("name").samples, ["Roland", "Daisy"]);
        assert_eq!(find("code").present, 2);
    }
}
