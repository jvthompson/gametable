//! Turning a source's records into card data with an [`ImportMapping`]: the cards, the sets and tag
//! groups they need, the typed fields their values suggest, and the images still to download.

use std::collections::{HashMap, HashSet};

use crate::json::JsonValue;
use crate::models::{CardDefinition, CardList, FieldDefinition, GameSet, TagGroup, infer_field_schema};
use crate::tag_match::encode_tag_entry;
use crate::uuid::new_v4_uuid;

use super::mapping::{ImportMapping, Target};
use super::scan::Record;

/// The set a card goes in when the mapping names none.
pub const DEFAULT_SET_ID: &str = "imported";
pub const DEFAULT_SET_NAME: &str = "Imported";

/// A card image that has to be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageJob {
    pub card_id: String,
    pub set_id: String,
    /// The file name inside the set's folder.
    pub file_name: String,
    pub url: String,
}

/// Something about the source worth telling the designer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportWarning {
    /// The 1-based position of the record in the source, when it is about one record.
    pub record_number: Option<usize>,
    pub message: String,
}

/// Everything an import builds from a source.
#[derive(Debug, Default)]
pub struct ImportOutput {
    pub cards: CardList,
    /// Sets in the order they first appear; a set's name is the first one seen for it.
    pub sets: Vec<GameSet>,
    pub tag_groups: Vec<TagGroup>,
    /// Typed fields for the keys the mapping fills.
    pub fields: Vec<FieldDefinition>,
    pub image_jobs: Vec<ImageJob>,
    pub warnings: Vec<ImportWarning>,
}

/// A name made safe to use as a folder or file name: letters, digits, `-` and `_`, anything else becomes `_`.
pub fn safe_file_name(text: &str) -> String {
    let cleaned: String =
        text.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    cleaned.trim_matches('_').to_string()
}

/// A web address with the characters that cannot appear in one written as `%XX` (spaces and non-ASCII
/// letters in a file name, mostly). Characters that already have a meaning in an address are left alone.
pub fn encode_url(url: &str) -> String {
    let mut encoded = String::with_capacity(url.len());
    for character in url.chars() {
        if character.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(character) {
            encoded.push(character);
        } else {
            let mut buffer = [0u8; 4];
            for byte in character.encode_utf8(&mut buffer).bytes() {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    encoded
}

/// An image file name with the characters Windows does not allow in a file name replaced by `_`.
pub fn safe_image_file_name(name: &str) -> String {
    name.trim().chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect()
}

/// The extension (with its dot) a URL's path ends in, or `.jpg` when it has none.
pub fn image_extension_of_url(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last_segment = path.rsplit('/').next().unwrap_or(path);
    match last_segment.rsplit_once('.') {
        Some((stem, extension))
            if !stem.is_empty()
                && (1..=5).contains(&extension.len())
                && extension.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            format!(".{}", extension.to_ascii_lowercase())
        }
        _ => ".jpg".to_string(),
    }
}

/// Builds the cards, sets, tag groups, fields and image jobs for `records`.
pub fn build_import(records: &[Record], mapping: &ImportMapping) -> ImportOutput {
    let mut output = ImportOutput::default();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut filled_field_keys: Vec<String> = Vec::new();
    let mut set_names: HashMap<String, String> = HashMap::new();
    let mut cards: Vec<CardDefinition> = Vec::new();

    let first_text =
        |record: &Record, target: &Target| mapping.first_for(target).and_then(|found| found.text_for(record));

    for (position, record) in records.iter().enumerate() {
        let record_number = position + 1;
        let Some(title) = first_text(record, &Target::Title) else {
            output
                .warnings
                .push(ImportWarning { record_number: Some(record_number), message: "Skipped: no title.".to_string() });
            continue;
        };
        let set_id = first_text(record, &Target::SetId)
            .map(|text| safe_file_name(&text))
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| DEFAULT_SET_ID.to_string());
        if let Some(name) = first_text(record, &Target::SetName) {
            set_names.entry(set_id.clone()).or_insert(name);
        }
        let wanted_id = first_text(record, &Target::Id)
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| format!("{}-{}", set_id, safe_file_name(&title)));
        let id = unique_id(&wanted_id, &mut used_ids, &mut output.warnings, record_number);

        let mut card = CardDefinition::new(id.clone(), title);
        card.set_id = Some(set_id.clone());

        let mut image_file = first_text(record, &Target::ImageFile).map(|name| safe_image_file_name(&name));
        let image_url = first_text(record, &Target::ImageUrl).map(|url| encode_url(url.trim()));
        if let Some(url) = &image_url {
            let file_name =
                image_file.clone().unwrap_or_else(|| format!("{}{}", safe_file_name(&id), image_extension_of_url(url)));
            output.image_jobs.push(ImageJob {
                card_id: id.clone(),
                set_id: set_id.clone(),
                file_name: file_name.clone(),
                url: url.clone(),
            });
            image_file = Some(file_name);
        }
        card.image_path = image_file.filter(|name| !name.is_empty());

        for field_mapping in &mapping.mappings {
            match &field_mapping.target {
                Target::Tag { group } => {
                    for item in field_mapping.values_for(record) {
                        let entry = encode_tag_entry(group, item.trim());
                        if !card.types.contains(&entry) {
                            card.types.push(entry);
                        }
                        add_tag(&mut output.tag_groups, group, item.trim());
                    }
                }
                Target::TagWhenYes { group, tag } => {
                    if field_mapping.text_for(record).is_some_and(|text| is_yes(&text)) {
                        let entry = encode_tag_entry(group, tag);
                        if !card.types.contains(&entry) {
                            card.types.push(entry);
                        }
                        add_tag(&mut output.tag_groups, group, tag);
                    }
                }
                Target::Field { key } => {
                    if let Some(value) = field_mapping.text_for(record) {
                        card.extra_fields.insert(key.as_str(), JsonValue::String(value));
                        if !filled_field_keys.contains(key) {
                            filled_field_keys.push(key.clone());
                        }
                    }
                }
                Target::FreeCard => {
                    card.is_free_card = field_mapping.text_for(record).is_some_and(|text| is_yes(&text))
                }
                Target::ScenarioCard => {
                    card.is_scenario_card = field_mapping.text_for(record).is_some_and(|text| is_yes(&text))
                }
                _ => {}
            }
        }
        if !output.sets.iter().any(|set| set.id == set_id) {
            output.sets.push(GameSet { id: set_id.clone(), name: set_id.clone(), pack_settings: Vec::new() });
        }
        cards.push(card);
    }
    for set in &mut output.sets {
        if let Some(name) = set_names.get(&set.id) {
            set.name = name.clone();
        } else if set.id == DEFAULT_SET_ID {
            set.name = DEFAULT_SET_NAME.to_string();
        }
    }
    output.cards = cards.into();
    // A typed description of the fields the mapping filled, from what their values look like.
    let inference = infer_field_schema(&output.cards);
    output.fields = inference.fields.into_iter().filter(|field| filled_field_keys.contains(&field.key)).collect();
    output
}

fn is_yes(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "true" | "yes" | "1" | "y")
}

fn add_tag(groups: &mut Vec<TagGroup>, group_name: &str, tag: &str) {
    if tag.is_empty() {
        return;
    }
    match groups.iter_mut().find(|group| group.name == group_name) {
        Some(group) => {
            if !group.tags.iter().any(|known| known == tag) {
                group.tags.push(tag.to_string());
            }
        }
        None => groups.push(TagGroup { id: new_v4_uuid(), name: group_name.to_string(), tags: vec![tag.to_string()] }),
    }
}

/// `wanted`, or `wanted-2`, `wanted-3`... when an earlier record already took it.
fn unique_id(
    wanted: &str,
    used: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    record_number: usize,
) -> String {
    if used.insert(wanted.to_string()) {
        return wanted.to_string();
    }
    let id = (2..)
        .map(|number| format!("{wanted}-{number}"))
        .find(|candidate| used.insert(candidate.clone()))
        .expect("a free id exists");
    warnings.push(ImportWarning {
        record_number: Some(record_number),
        message: format!("The id \"{wanted}\" is already used, so this card is \"{id}\"."),
    });
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::mapping::{FieldMapping, MatchBy, SourceValue, Transform};
    use crate::import::scan::{extract_records, parse_source};
    use crate::models::FieldKind;

    fn arkham_mapping() -> ImportMapping {
        let field = |path: &str| SourceValue::Field(path.to_string());
        ImportMapping {
            name: "Test".into(),
            record_path: "cards".into(),
            match_by: MatchBy::Id,
            mappings: vec![
                FieldMapping::new(field("code"), Target::Id),
                FieldMapping::new(field("name"), Target::Title),
                FieldMapping::new(field("pack_code"), Target::SetId),
                FieldMapping::new(field("pack_name"), Target::SetName),
                FieldMapping::new(field("type"), Target::Tag { group: "Type".into() }),
                FieldMapping::new(field("traits"), Target::Tag { group: "Trait".into() })
                    .with_transform(Transform::Split(".".into())),
                FieldMapping::new(field("cost"), Target::Field { key: "cost".into() }),
                FieldMapping::new(field("unique"), Target::Field { key: "unique".into() }),
                FieldMapping::new(
                    SourceValue::Template("https://img.test/{pack_code}/{code}.png?v=2".into()),
                    Target::ImageUrl,
                ),
            ],
        }
    }

    const SOURCE: &str = r#"{"cards": [
        {"code": "01001", "name": "Roland", "pack_code": "core", "pack_name": "Core Set", "type": "Investigator", "traits": "Agency. Detective.", "cost": 0, "unique": true},
        {"code": "01002", "name": "Daisy", "pack_code": "core", "pack_name": "Core Set", "type": "Investigator", "traits": "Miskatonic.", "cost": 2, "unique": false},
        {"code": "02001", "name": "Dagger", "pack_code": "dwl", "type": "Asset", "traits": "Item. Weapon.", "cost": 1, "unique": false},
        {"code": "02001", "name": "Dagger again", "pack_code": "dwl", "type": "Asset"},
        {"code": "x", "pack_code": "dwl"}
    ]}"#;

    #[test]
    fn records_become_cards_sets_tags_fields_and_image_jobs() {
        let records = extract_records(&parse_source(SOURCE).unwrap(), "cards");
        let output = build_import(&records, &arkham_mapping());

        assert_eq!(output.cards.len(), 4, "the record without a title is skipped");
        let roland = &output.cards[0];
        assert_eq!(
            (roland.id.as_str(), roland.card_title.as_str(), roland.set_id.as_deref()),
            ("01001", "Roland", Some("core"))
        );
        assert_eq!(roland.types, ["Type|Investigator", "Trait|Agency", "Trait|Detective"]);
        assert_eq!(roland.extra_fields.get("cost").and_then(JsonValue::as_str), Some("0"));
        assert_eq!(roland.image_path.as_deref(), Some("01001.png"));

        let sets: Vec<(&str, &str)> = output.sets.iter().map(|set| (set.id.as_str(), set.name.as_str())).collect();
        assert_eq!(sets, [("core", "Core Set"), ("dwl", "dwl")]);
        let trait_group = output.tag_groups.iter().find(|group| group.name == "Trait").unwrap();
        assert_eq!(trait_group.tags, ["Agency", "Detective", "Miskatonic", "Item", "Weapon"]);

        let kinds: Vec<(&str, FieldKind)> =
            output.fields.iter().map(|field| (field.key.as_str(), field.kind)).collect();
        assert!(kinds.contains(&("cost", FieldKind::Integer)));
        assert!(kinds.contains(&("unique", FieldKind::Flag)));

        assert_eq!(output.image_jobs.len(), 4);
        assert_eq!(output.image_jobs[0].url, "https://img.test/core/01001.png?v=2");
        assert_eq!(
            (output.image_jobs[0].set_id.as_str(), output.image_jobs[0].file_name.as_str()),
            ("core", "01001.png")
        );
    }

    #[test]
    fn a_repeated_id_is_made_unique_and_reported() {
        let records = extract_records(&parse_source(SOURCE).unwrap(), "cards");
        let output = build_import(&records, &arkham_mapping());
        let ids: Vec<&str> = output.cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(ids, ["01001", "01002", "02001", "02001-2"]);
        assert!(
            output
                .warnings
                .iter()
                .any(|warning| warning.record_number == Some(4) && warning.message.contains("already used"))
        );
        assert!(
            output
                .warnings
                .iter()
                .any(|warning| warning.record_number == Some(5) && warning.message.contains("no title"))
        );
    }

    #[test]
    fn without_a_set_or_id_mapping_cards_get_a_default_set_and_a_derived_id() {
        let mapping = ImportMapping {
            mappings: vec![FieldMapping::new(SourceValue::Field("name".into()), Target::Title)],
            ..ImportMapping::default()
        };
        let records = extract_records(&parse_source(r#"[{"name": "Fire Bolt!"}]"#).unwrap(), "");
        let output = build_import(&records, &mapping);
        assert_eq!(output.cards[0].id, "imported-Fire_Bolt");
        assert_eq!(output.cards[0].set_id.as_deref(), Some("imported"));
        assert_eq!(output.sets[0].name, "Imported");
    }

    #[test]
    fn image_addresses_and_file_names_are_made_safe() {
        assert_eq!(
            encode_url("https://x.test/a b/D\u{fa}rin's Bane.jpg?v=1&w=2"),
            "https://x.test/a%20b/D%C3%BArin's%20Bane.jpg?v=1&w=2"
        );
        assert_eq!(encode_url("https://x.test/already%20fine.png"), "https://x.test/already%20fine.png");
        assert_eq!(safe_image_file_name(" Who? Me: \"Yes\".jpg "), "Who_ Me_ _Yes_.jpg");
    }

    #[test]
    fn file_names_and_image_extensions_are_made_safe() {
        assert_eq!(safe_file_name(" A/B: c? "), "A_B__c");
        assert_eq!(image_extension_of_url("https://x/y/z.PNG?size=big"), ".png");
        assert_eq!(image_extension_of_url("https://x/y/z"), ".jpg");
        assert_eq!(image_extension_of_url("https://x.com/"), ".jpg");
    }
}
