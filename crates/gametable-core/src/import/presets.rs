//! Ready-made mappings: built-in presets for sources people commonly have, and a guesser that proposes a
//! mapping for any source from its field names and values. Both only propose; the wizard lets the designer change everything.

use crate::models::label_from_key;

use super::mapping::{FieldMapping, ImportMapping, MatchBy, SourceValue, Target, Transform};
use super::scan::{FieldSummary, SourceKind};

/// A built-in mapping for a known source shape.
pub struct ImportPreset {
    pub name: &'static str,
    pub description: &'static str,
    /// Field paths a source must have to be recognised as this shape.
    signature: &'static [&'static str],
    /// Also bring in every source field the preset doesn't name, as card fields.
    pub keeps_other_fields: bool,
    build: fn() -> ImportMapping,
}

impl ImportPreset {
    /// Whether a scan of a source has every field this preset recognises it by.
    pub fn recognizes(&self, fields: &[FieldSummary]) -> bool {
        self.signature.iter().all(|path| fields.iter().any(|field| field.path == *path))
    }

    pub fn mapping(&self) -> ImportMapping {
        (self.build)()
    }

    /// The mapping, with the fields it doesn't name added as card fields when the preset asks for that.
    pub fn mapping_for(&self, fields: &[FieldSummary]) -> ImportMapping {
        let mapping = self.mapping();
        if self.keeps_other_fields { add_unmapped_fields(mapping, fields) } else { mapping }
    }
}

/// The presets, most specific first.
pub fn built_in_presets() -> Vec<ImportPreset> {
    vec![
        ImportPreset {
            name: "Middle-earth: The Wizards (meccg cards.json)",
            description: "Sets of cards keyed by id with names, text and quotes per language and an attributes group.",
            signature: &["id", "set", "name.en", "type", "alignment", "image", "^imageBaseUrl.en"],
            keeps_other_fields: true,
            build: middle_earth,
        },
        ImportPreset {
            name: "Star Wars Destiny (swdestinydb cards.json)",
            description: "Cards with set_code, faction_code, affiliation_name and a die in sides.",
            signature: &["code", "set_code", "faction_code", "affiliation_name", "rarity_name"],
            keeps_other_fields: false,
            build: star_wars_destiny,
        },
        ImportPreset {
            name: "ArkhamDB cards",
            description: "Cards with pack_code, type_name and traits, as served by arkhamdb.com.",
            signature: &["code", "pack_code", "pack_name", "type_name", "faction_name"],
            keeps_other_fields: false,
            build: arkham_db,
        },
        ImportPreset {
            name: "Scryfall bulk data",
            description: "Cards with set, set_name, type_line and image_uris (default cards or oracle cards).",
            signature: &["id", "set", "set_name", "type_line", "rarity"],
            keeps_other_fields: false,
            build: scryfall,
        },
    ]
}

/// The first built-in preset that recognises these fields.
pub fn recognize_preset(fields: &[FieldSummary]) -> Option<ImportPreset> {
    built_in_presets().into_iter().find(|preset| preset.recognizes(fields))
}

fn field(path: &str) -> SourceValue {
    SourceValue::Field(path.to_string())
}

fn tag(path: &str, group: &str) -> FieldMapping {
    FieldMapping::new(field(path), Target::Tag { group: group.to_string() })
}

fn tag_when_yes(path: &str, group: &str, tag: &str) -> FieldMapping {
    FieldMapping::new(field(path), Target::TagWhenYes { group: group.to_string(), tag: tag.to_string() })
}

/// A card field from HTML text.
fn clean_value(path: &str, key: &str) -> FieldMapping {
    value(path, key).with_transform(Transform::StripHtml)
}

fn value(path: &str, key: &str) -> FieldMapping {
    FieldMapping::new(field(path), Target::Field { key: key.to_string() })
}

fn star_wars_destiny() -> ImportMapping {
    ImportMapping {
        name: "Star Wars Destiny".to_string(),
        record_path: String::new(),
        match_by: MatchBy::Id,
        mappings: vec![
            FieldMapping::new(field("code"), Target::Id),
            FieldMapping::new(field("name"), Target::Title),
            FieldMapping::new(field("set_code"), Target::SetId),
            FieldMapping::new(field("set_name"), Target::SetName),
            FieldMapping::new(field("imagesrc"), Target::ImageUrl),
            FieldMapping::new(field("imagesrc"), Target::ImageFile)
                .with_transform(Transform::TakeAfterLast("/".to_string())),
            tag("type_name", "Type"),
            FieldMapping::new(field("faction_code"), Target::Tag { group: "Color".to_string() })
                .with_transform(Transform::TitleCase),
            tag("affiliation_name", "Affiliation"),
            tag("rarity_name", "Rarity"),
            tag("subtypes[].name", "Subtype"),
            tag_when_yes("is_unique", "Properties", "Unique"),
            tag_when_yes("has_die", "Properties", "Has Die"),
            tag_when_yes("has_errata", "Properties", "Has Errata"),
            tag_when_yes("flip_card", "Properties", "Flip Card"),
            FieldMapping::new(
                field("points"),
                Target::TagWhenYes { group: "Properties".to_string(), tag: "Can Be Elite".to_string() },
            )
            .with_transform(Transform::YesIfContains("/".to_string())),
            clean_value("subtitle", "Subtitle"),
            value("cost", "Cost"),
            value("health", "Health"),
            value("points", "Points"),
            value("deck_limit", "Deck Limit"),
            clean_value("text", "Text"),
            clean_value("flavor", "Flavor"),
            clean_value("illustrator", "Illustrator"),
            value("position", "Card Number"),
            value("reprint_of", "Reprint Of"),
            value("reprints", "Reprints"),
            value("parallel_die", "Parallel Die"),
        ],
    }
}

fn middle_earth() -> ImportMapping {
    ImportMapping {
        name: "Middle-earth: The Wizards".to_string(),
        record_path: "cards".to_string(),
        match_by: MatchBy::Id,
        mappings: vec![
            FieldMapping::new(field("id"), Target::Id),
            FieldMapping::new(field("name.en"), Target::Title),
            FieldMapping::new(field("set"), Target::SetId),
            FieldMapping::new(field("^name.en"), Target::SetName),
            FieldMapping::new(field("image"), Target::ImageFile),
            FieldMapping::new(SourceValue::Template("{^imageBaseUrl.en}{image}".to_string()), Target::ImageUrl),
            tag("type", "Type"),
            tag("alignment", "Alignment"),
            tag("rarity", "Rarity"),
            tag("attributes.race", "Race"),
            tag("attributes.subtype", "Subtype"),
            clean_value("text.en", "Text"),
            clean_value("quote.en", "Quote"),
            value("artist", "Artist"),
        ],
    }
}

fn arkham_db() -> ImportMapping {
    ImportMapping {
        name: "ArkhamDB".to_string(),
        record_path: String::new(),
        match_by: MatchBy::Id,
        mappings: vec![
            FieldMapping::new(field("code"), Target::Id),
            FieldMapping::new(field("name"), Target::Title),
            FieldMapping::new(field("pack_code"), Target::SetId),
            FieldMapping::new(field("pack_name"), Target::SetName),
            FieldMapping::new(SourceValue::Template("https://arkhamdb.com{imagesrc}".to_string()), Target::ImageUrl),
            tag("type_name", "Type"),
            tag("faction_name", "Faction"),
            FieldMapping::new(field("traits"), Target::Tag { group: "Traits".to_string() })
                .with_transform(Transform::Split(".".to_string())),
            value("cost", "Cost"),
            value("xp", "XP"),
            value("health", "Health"),
            value("sanity", "Sanity"),
            value("slot", "Slot"),
            value("text", "Text"),
            value("flavor", "Flavor"),
            value("illustrator", "Illustrator"),
            value("quantity", "Quantity"),
            value("deck_limit", "Deck Limit"),
            value("is_unique", "Unique"),
        ],
    }
}

fn scryfall() -> ImportMapping {
    ImportMapping {
        name: "Scryfall".to_string(),
        record_path: String::new(),
        match_by: MatchBy::Id,
        mappings: vec![
            FieldMapping::new(field("id"), Target::Id),
            FieldMapping::new(field("name"), Target::Title),
            FieldMapping::new(field("set"), Target::SetId),
            FieldMapping::new(field("set_name"), Target::SetName),
            FieldMapping::new(field("image_uris.normal"), Target::ImageUrl),
            tag("rarity", "Rarity"),
            tag("colors", "Color"),
            FieldMapping::new(field("type_line"), Target::Tag { group: "Type".to_string() })
                .with_transform(Transform::Split(" ".to_string())),
            value("mana_cost", "Mana Cost"),
            value("cmc", "Mana Value"),
            value("oracle_text", "Text"),
            value("flavor_text", "Flavor"),
            value("artist", "Artist"),
            value("power", "Power"),
            value("toughness", "Toughness"),
            value("collector_number", "Collector Number"),
        ],
    }
}

/// The first of `candidates` (a field path, compared ignoring case) the source has.
fn first_present<'a>(fields: &'a [FieldSummary], candidates: &[&str]) -> Option<&'a FieldSummary> {
    candidates.iter().find_map(|candidate| fields.iter().find(|field| field.path.eq_ignore_ascii_case(candidate)))
}

/// Values that are image file names (`Abductor.jpg`).
fn looks_like_image_files(field: &FieldSummary) -> bool {
    const EXTENSIONS: [&str; 5] = [".jpg", ".jpeg", ".png", ".webp", ".gif"];
    !field.samples.is_empty()
        && field.samples.iter().all(|sample| {
            let lowered = sample.to_ascii_lowercase();
            EXTENSIONS.iter().any(|extension| lowered.ends_with(extension)) && !sample.starts_with("http")
        })
}

/// The languages a source may write values in; only English is imported (`name.en`), the others are skipped.
const LANGUAGE_CODES: [&str; 20] = [
    "es", "fr", "de", "it", "nl", "fi", "ja", "pt", "ru", "zh", "ko", "pl", "sv", "da", "no", "cs", "hu", "tr", "ar",
    "he",
];

/// A translation of a value: `name.es`, `text.fr`, `imageBaseUrl.enOriginal`.
fn is_translation_path(path: &str) -> bool {
    let Some((_, last)) = path.rsplit_once('.') else { return false };
    LANGUAGE_CODES.contains(&last)
        || (last.len() > 2 && last.starts_with("en") && last[2..].starts_with(char::is_uppercase))
}

/// A short name for a field from its path: `attributes.race` -> `attributes_race`, `text.en` -> `text`.
fn plain_name(path: &str) -> String {
    path.strip_suffix(".en")
        .unwrap_or(path)
        .replace(['.', '[', ']'], "_")
        .replace("__", "_")
        .trim_end_matches('_')
        .to_string()
}

fn looks_like_urls(field: &FieldSummary) -> bool {
    !field.samples.is_empty()
        && field.samples.iter().all(|sample| sample.starts_with("http://") || sample.starts_with("https://"))
}

/// A field that repeats a few values across many records reads as a category (a tag group).
fn looks_like_category(field: &FieldSummary) -> bool {
    match field.kind {
        SourceKind::Text | SourceKind::List => {
            !field.distinct_is_capped
                && field.distinct >= 1
                && field.distinct <= 30
                && field.distinct * 2 <= field.present.max(1)
        }
        SourceKind::Number | SourceKind::Flag => false,
    }
}

/// A mapping guessed from the field names and values of a scan: what looks like an id, title, set and
/// image address is mapped to those; categories become tag groups; everything else a card field.
pub fn suggest_mapping(fields: &[FieldSummary], record_path: &str) -> ImportMapping {
    let mut mapping = ImportMapping {
        name: String::new(),
        record_path: record_path.to_string(),
        match_by: MatchBy::Id,
        mappings: Vec::new(),
    };
    let mut used: Vec<String> = Vec::new();
    let mut map = |mapping: &mut ImportMapping, found: Option<&FieldSummary>, target: Target| {
        if let Some(found) = found {
            mapping.mappings.push(FieldMapping::new(field(&found.path), target));
            used.push(found.path.clone());
        }
    };
    let id = first_present(fields, &["code", "id", "uuid", "card_id", "cardid", "key", "^code", "^id"])
        .filter(|found| !found.path.starts_with('^'));
    map(&mut mapping, id, Target::Id);
    let title = first_present(fields, &["name", "title", "card_name", "cardname", "name.en", "title.en"]);
    map(&mut mapping, title, Target::Title);
    let set_id = first_present(
        fields,
        &[
            "set_code",
            "pack_code",
            "setcode",
            "set",
            "expansion",
            "pack",
            "edition",
            "^code",
            "^id",
            "^set",
            "^abbreviation",
        ],
    );
    map(&mut mapping, set_id, Target::SetId);
    let set_name = first_present(
        fields,
        &["set_name", "pack_name", "expansion_name", "setname", "^name", "^title", "^name.en", "^title.en"],
    );
    map(&mut mapping, set_name, Target::SetName);
    let image = first_present(
        fields,
        &[
            "imagesrc",
            "image_url",
            "imageurl",
            "image",
            "img",
            "image_uris.normal",
            "image_uris.large",
            "image_uris.png",
            "images.large",
        ],
    )
    .filter(|found| looks_like_urls(found));
    map(&mut mapping, image, Target::ImageUrl);
    if image.is_none() {
        // Only a file name on the card (`Abductor.jpg`), perhaps with the web folder of the images on the set.
        let file = first_present(fields, &["image", "img", "imagefile", "image_file", "file", "filename", "picture"])
            .filter(|found| looks_like_image_files(found));
        if let Some(file) = file {
            map(&mut mapping, Some(file), Target::ImageFile);
            let base = fields
                .iter()
                .find(|found| looks_like_urls(found) && found.samples.iter().all(|sample| sample.ends_with('/')));
            if let Some(base) = base {
                let template = SourceValue::Template(format!("{{{}}}{{{}}}", base.path, file.path));
                mapping.mappings.push(FieldMapping::new(template, Target::ImageUrl));
                used.push(base.path.clone());
            }
        }
    }

    for summary in fields {
        if used.contains(&summary.path) || summary.path.starts_with('^') || is_translation_path(&summary.path) {
            continue;
        }
        if summary.kind == SourceKind::Text && looks_like_urls(summary) {
            continue;
        }
        if looks_like_category(summary) {
            let name = plain_name(&summary.path);
            let group =
                label_from_key(name.trim_end_matches("_name").trim_end_matches("_code").trim_end_matches("_id"));
            mapping.mappings.push(FieldMapping::new(field(&summary.path), Target::Tag { group }));
        } else {
            let key = plain_name(&summary.path);
            mapping.mappings.push(FieldMapping::new(field(&summary.path), Target::Field { key }));
        }
    }
    mapping
}

/// `mapping` plus a card field for every plain source field it doesn't use yet (nothing already mapped changes).
pub fn add_unmapped_fields(mut mapping: ImportMapping, fields: &[FieldSummary]) -> ImportMapping {
    let uses = |mapping: &ImportMapping, path: &str| {
        mapping.mappings.iter().any(|existing| match &existing.source {
            SourceValue::Field(used) => used == path,
            SourceValue::Template(template) => template.contains(&format!("{{{path}}}")),
        })
    };
    for summary in fields {
        if summary.path.starts_with('^') || is_translation_path(&summary.path) || uses(&mapping, &summary.path) {
            continue;
        }
        if summary.kind == SourceKind::Text && looks_like_urls(summary) {
            continue;
        }
        let key = plain_name(&summary.path);
        mapping.mappings.push(FieldMapping::new(field(&summary.path), Target::Field { key }));
    }
    mapping
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::build::build_import;
    use crate::import::scan::{extract_records, parse_source, summarize_fields};

    fn arkham_like() -> String {
        let cards: Vec<String> = (1..=30)
            .map(|number| {
                format!(
                    r#"{{"code": "{:05}", "name": "Card {number}", "pack_code": "core", "pack_name": "Core Set", "type_name": "{}", "faction_name": "{}", "traits": "Item. Weapon.", "cost": {}, "text": "Does thing {number}.", "imagesrc": "/bundles/cards/{:05}.png"}}"#,
                    number,
                    if number % 2 == 0 { "Asset" } else { "Event" },
                    ["Guardian", "Seeker", "Rogue"][number % 3],
                    number % 5,
                    number
                )
            })
            .collect();
        format!("[{}]", cards.join(","))
    }

    #[test]
    fn the_preset_for_arkhamdb_is_recognised_and_builds_cards() {
        let records = extract_records(&parse_source(&arkham_like()).unwrap(), "");
        let fields = summarize_fields(&records);
        let preset = recognize_preset(&fields).expect("recognised");
        assert!(preset.name.starts_with("ArkhamDB"));
        let output = build_import(&records, &preset.mapping());
        assert_eq!(output.cards.len(), 30);
        assert_eq!(output.image_jobs[0].url, "https://arkhamdb.com/bundles/cards/00001.png");
        assert!(output.tag_groups.iter().any(|group| group.name == "Traits" && group.tags == ["Item", "Weapon"]));
    }

    #[test]
    fn a_source_no_preset_knows_is_guessed_from_its_field_names_and_values() {
        let source = r#"[
            {"uuid": "a", "title": "Alpha", "expansion": "X", "kind": "Spell", "power": 3, "pic": "https://x/a.png"},
            {"uuid": "b", "title": "Beta", "expansion": "X", "kind": "Spell", "power": 5, "pic": "https://x/b.png"},
            {"uuid": "c", "title": "Gamma", "expansion": "X", "kind": "Spell", "power": 1, "pic": "https://x/c.png"},
            {"uuid": "d", "title": "Delta", "expansion": "X", "kind": "Beast", "power": 2, "pic": "https://x/d.png"},
            {"uuid": "e", "title": "Eps", "expansion": "X", "kind": "Beast", "power": 9, "pic": "https://x/e.png"},
            {"uuid": "f", "title": "Zeta", "expansion": "X", "kind": "Beast", "power": 4, "pic": "https://x/f.png"}
        ]"#;
        let records = extract_records(&parse_source(source).unwrap(), "");
        let fields = summarize_fields(&records);
        assert!(recognize_preset(&fields).is_none());
        let mapping = suggest_mapping(&fields, "");
        let target_of = |path: &str| {
            mapping
                .mappings
                .iter()
                .find(|found| found.source == SourceValue::Field(path.to_string()))
                .map(|found| found.target.clone())
        };
        assert_eq!(target_of("uuid"), Some(Target::Id));
        assert_eq!(target_of("title"), Some(Target::Title));
        assert_eq!(target_of("expansion"), Some(Target::SetId));
        assert_eq!(target_of("kind"), Some(Target::Tag { group: "Kind".to_string() }));
        assert_eq!(target_of("power"), Some(Target::Field { key: "power".to_string() }));
        assert_eq!(target_of("pic"), None, "an address that is not a known image field is left for the designer");
    }

    #[test]
    fn cards_in_tables_keyed_by_id_with_languages_are_recognised_and_guessed() {
        let source = r#"{
            "TW": {"id": "TW", "name": {"en": "The Wizards", "es": "Los Magos"}, "imageBaseUrl": {"en": "https://cdn.test/en/tw/", "enOriginal": "https://cdn.test/o/tw/"},
                   "cards": {
                       "TW-1": {"id": "TW-1", "set": "TW", "name": {"en": "Abductor", "es": "Secuestrador"}, "type": "Hazard", "alignment": "Neutral",
                                "attributes": {"race": "Men", "subtype": "Creature", "prowess": "10"}, "text": {"en": "<p><i>Man.</i> One Strike.</p>"}, "image": "Abductor.jpg", "rarity": "CA"},
                       "TW-2": {"id": "TW-2", "set": "TW", "name": {"en": "Adamant Helm"}, "type": "Resource", "alignment": "Neutral",
                                "attributes": {"mind": "2"}, "text": {"en": "Item."}, "image": "Adamant Helm.jpg", "rarity": "CA"}}}
        }"#;
        let root = parse_source(source).unwrap();
        let records = extract_records(&root, "cards");
        let fields = summarize_fields(&records);
        let preset = recognize_preset(&fields).expect("recognised");
        assert!(preset.name.starts_with("Middle-earth"));
        let output = build_import(&records, &preset.mapping_for(&fields));
        assert_eq!(output.cards.len(), 2);
        assert_eq!(output.cards[0].card_title, "Abductor");
        assert_eq!(output.cards[0].image_path.as_deref(), Some("Abductor.jpg"));
        assert_eq!(output.cards[0].extra_fields.get("Text").and_then(|value| value.as_str()), Some("Man. One Strike."));
        assert_eq!(output.cards[0].extra_fields.get("attributes_prowess").and_then(|value| value.as_str()), Some("10"));
        assert!(output.cards[0].extra_fields.keys().all(|key| !key.contains("_es")), "translations are not imported");
        assert_eq!(output.sets[0].name, "The Wizards");
        assert_eq!(
            output.image_jobs[1].url, "https://cdn.test/en/tw/Adamant%20Helm.jpg",
            "spaces in file names are encoded"
        );

        // The guess alone finds the same title, set, image file and image address.
        let guessed = suggest_mapping(&fields, "cards");
        let guessed_output = build_import(&records, &guessed);
        assert_eq!(guessed_output.cards[1].card_title, "Adamant Helm");
        assert_eq!(guessed_output.sets[0].name, "The Wizards");
        assert_eq!(guessed_output.image_jobs[0].url, "https://cdn.test/en/tw/Abductor.jpg");
        assert!(
            guessed_output.cards[0].extra_fields.keys().all(|key| !key.contains("_es") && !key.contains("Original"))
        );
    }

    #[test]
    fn cards_inside_sets_guess_the_set_from_the_holder() {
        let source = r#"{"sets": [{"code": "A", "name": "Set A", "cards": [{"id": "1", "name": "One"}, {"id": "2", "name": "Two"}]}]}"#;
        let records = extract_records(&parse_source(source).unwrap(), "sets.cards");
        let mapping = suggest_mapping(&summarize_fields(&records), "sets.cards");
        let output = build_import(&records, &mapping);
        assert_eq!(output.sets[0].id, "A");
        assert_eq!(output.sets[0].name, "Set A");
    }

    #[test]
    fn unmapped_fields_can_be_added_as_card_fields_without_changing_the_rest() {
        let records = extract_records(&parse_source(&arkham_like()).unwrap(), "");
        let fields = summarize_fields(&records);
        let base = ImportMapping {
            mappings: vec![FieldMapping::new(field("name"), Target::Title)],
            ..ImportMapping::default()
        };
        let full = add_unmapped_fields(base.clone(), &fields);
        assert_eq!(full.mappings[0], base.mappings[0]);
        assert!(full.mappings.iter().any(|found| found.target == Target::Field { key: "cost".to_string() }));
        assert!(full.mappings.iter().filter(|found| found.source == field("name")).count() == 1);
    }
}
