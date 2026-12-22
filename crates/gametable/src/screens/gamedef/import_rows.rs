//! The import wizard's mapping table as plain data: one row per source field saying where it goes. Rows
//! convert to and from an [`ImportMapping`], so a preset or a saved profile fills the table and the table
//! builds the mapping the import uses. Parts of a mapping the table cannot show (a transform chain, a
//! second use of the same field) are carried along unchanged as `extras`.

use gametable_core::import::{FieldMapping, FieldSummary, ImportMapping, MatchBy, SourceValue, Target, Transform};
use gametable_core::models::label_from_key;

/// What a row's value becomes (a [`Target`] without its name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetChoice {
    Ignore,
    Id,
    Title,
    SetId,
    SetName,
    Tag,
    TagWhenYes,
    Field,
    FreeCard,
    ScenarioCard,
}

impl TargetChoice {
    pub const ALL: [TargetChoice; 10] = [
        TargetChoice::Ignore,
        TargetChoice::Id,
        TargetChoice::Title,
        TargetChoice::SetId,
        TargetChoice::SetName,
        TargetChoice::Tag,
        TargetChoice::TagWhenYes,
        TargetChoice::Field,
        TargetChoice::FreeCard,
        TargetChoice::ScenarioCard,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TargetChoice::Ignore => "Don't import",
            TargetChoice::Id => "Card ID",
            TargetChoice::Title => "Card title",
            TargetChoice::SetId => "Set (ID)",
            TargetChoice::SetName => "Set name",
            TargetChoice::Tag => "Tag group",
            TargetChoice::TagWhenYes => "Tag if yes",
            TargetChoice::Field => "Card field",
            TargetChoice::FreeCard => "Free card flag",
            TargetChoice::ScenarioCard => "Scenario card flag",
        }
    }

    /// Whether the row also asks for a name (the tag group's name, the field's key).
    pub fn needs_name(self) -> bool {
        matches!(self, TargetChoice::Tag | TargetChoice::TagWhenYes | TargetChoice::Field)
    }

    fn of(target: &Target) -> Option<(TargetChoice, String)> {
        Some(match target {
            Target::Ignore => (TargetChoice::Ignore, String::new()),
            Target::Id => (TargetChoice::Id, String::new()),
            Target::Title => (TargetChoice::Title, String::new()),
            Target::SetId => (TargetChoice::SetId, String::new()),
            Target::SetName => (TargetChoice::SetName, String::new()),
            Target::Tag { group } => (TargetChoice::Tag, group.clone()),
            Target::TagWhenYes { group, tag } => (TargetChoice::TagWhenYes, format!("{group}|{tag}")),
            Target::Field { key } => (TargetChoice::Field, key.clone()),
            Target::FreeCard => (TargetChoice::FreeCard, String::new()),
            Target::ScenarioCard => (TargetChoice::ScenarioCard, String::new()),
            Target::ImageFile | Target::ImageUrl => return None,
        })
    }

    fn target(self, name: &str) -> Target {
        match self {
            TargetChoice::Ignore => Target::Ignore,
            TargetChoice::Id => Target::Id,
            TargetChoice::Title => Target::Title,
            TargetChoice::SetId => Target::SetId,
            TargetChoice::SetName => Target::SetName,
            TargetChoice::Tag => Target::Tag { group: name.to_string() },
            TargetChoice::TagWhenYes => {
                let (group, tag) = name.split_once('|').unwrap_or(("Properties", name));
                Target::TagWhenYes { group: group.trim().to_string(), tag: tag.trim().to_string() }
            }
            TargetChoice::Field => Target::Field { key: name.to_string() },
            TargetChoice::FreeCard => Target::FreeCard,
            TargetChoice::ScenarioCard => Target::ScenarioCard,
        }
    }
}

/// One source field in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: String,
    pub choice: TargetChoice,
    /// The tag group's name or the field's key, for the choices that need one.
    pub name: String,
    /// When not empty, the value is split into a list at this text (traits written "Agency. Detective.").
    pub split_on: String,
}

impl Row {
    pub fn ignored(path: &str) -> Row {
        Row { path: path.to_string(), choice: TargetChoice::Ignore, name: String::new(), split_on: String::new() }
    }

    /// The name to offer when the row is first sent to a tag group or a field.
    pub fn default_name_for(&self, choice: TargetChoice) -> String {
        match choice {
            TargetChoice::Tag => label_from_key(self.path.trim_end_matches("_name").trim_end_matches("_code")),
            TargetChoice::TagWhenYes => format!("Properties|{}", label_from_key(&self.path)),
            TargetChoice::Field => self.path.replace('.', "_"),
            _ => String::new(),
        }
    }
}

/// The table's state: rows, the image address, and what the table cannot show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MappingTable {
    pub rows: Vec<Row>,
    /// Where each card's image is downloaded from: text with `{field}` placeholders; empty for none.
    pub image_address: String,
    /// Mappings carried through unchanged.
    pub extras: Vec<FieldMapping>,
    pub match_by_title_and_set: bool,
}

impl MappingTable {
    /// The table for `mapping` over the scanned `fields`.
    pub fn from_mapping(fields: &[FieldSummary], mapping: &ImportMapping) -> MappingTable {
        let mut table = MappingTable {
            rows: fields.iter().map(|field| Row::ignored(&field.path)).collect(),
            match_by_title_and_set: mapping.match_by == MatchBy::TitleAndSet,
            ..MappingTable::default()
        };
        for existing in &mapping.mappings {
            if existing.target == Target::ImageUrl {
                match (&existing.source, existing.transforms.is_empty(), table.image_address.is_empty()) {
                    (SourceValue::Field(path), true, true) => table.image_address = format!("{{{path}}}"),
                    (SourceValue::Template(template), true, true) => table.image_address = template.clone(),
                    _ => table.extras.push(existing.clone()),
                }
                continue;
            }
            let split = match existing.transforms.as_slice() {
                [] => Some(String::new()),
                [Transform::Split(separator)] => Some(separator.clone()),
                _ => None,
            };
            let row = match &existing.source {
                SourceValue::Field(path) => {
                    table.rows.iter_mut().find(|row| &row.path == path && row.choice == TargetChoice::Ignore)
                }
                SourceValue::Template(_) => None,
            };
            match (row, TargetChoice::of(&existing.target), split) {
                (Some(row), Some((choice, name)), Some(split)) => {
                    row.choice = choice;
                    row.name = name;
                    row.split_on = split;
                }
                _ => table.extras.push(existing.clone()),
            }
        }
        table
    }

    /// The mapping the table describes.
    pub fn to_mapping(&self, name: &str, record_path: &str) -> ImportMapping {
        let mut mappings = Vec::new();
        for row in self.rows.iter().filter(|row| row.choice != TargetChoice::Ignore) {
            let mut field = FieldMapping::new(SourceValue::Field(row.path.clone()), row.choice.target(row.name.trim()));
            if !row.split_on.is_empty() {
                field = field.with_transform(Transform::Split(row.split_on.clone()));
            }
            mappings.push(field);
        }
        if !self.image_address.trim().is_empty() {
            mappings.push(FieldMapping::new(
                SourceValue::Template(self.image_address.trim().to_string()),
                Target::ImageUrl,
            ));
        }
        mappings.extend(self.extras.iter().cloned());
        ImportMapping {
            name: name.to_string(),
            record_path: record_path.to_string(),
            mappings,
            match_by: if self.match_by_title_and_set { MatchBy::TitleAndSet } else { MatchBy::Id },
        }
    }

    /// What is missing before the import can run (a title is needed), or `None`.
    pub fn problem(&self) -> Option<&'static str> {
        if !self.rows.iter().any(|row| row.choice == TargetChoice::Title)
            && !self.extras.iter().any(|extra| extra.target == Target::Title)
        {
            return Some("Choose which field is the card title.");
        }
        let unnamed = self.rows.iter().any(|row| row.choice.needs_name() && row.name.trim().is_empty());
        if unnamed {
            return Some("A tag group or field needs a name.");
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::import::{build_import, extract_records, parse_source, recognize_preset, summarize_fields};

    fn fields_of(source: &str) -> Vec<FieldSummary> {
        summarize_fields(&extract_records(&parse_source(source).unwrap(), ""))
    }

    #[test]
    fn a_table_rebuilds_the_mapping_it_was_made_from() {
        let source = r#"[{"code": "1", "name": "A", "pack_code": "c", "pack_name": "Core", "type_name": "Asset", "faction_name": "Seeker", "traits": "Item. Tool.", "imagesrc": "/x/1.png"}]"#;
        let fields = fields_of(source);
        let preset = recognize_preset(&fields).expect("arkhamdb is recognised");
        let mapping = preset.mapping();
        let table = MappingTable::from_mapping(&fields, &mapping);
        assert_eq!(table.image_address, "https://arkhamdb.com{imagesrc}");
        let traits = table.rows.iter().find(|row| row.path == "traits").unwrap();
        assert_eq!((traits.choice, traits.name.as_str(), traits.split_on.as_str()), (TargetChoice::Tag, "Traits", "."));
        let rebuilt = table.to_mapping(&mapping.name, &mapping.record_path);
        // Both mappings make the same cards from the source.
        let records = extract_records(&parse_source(source).unwrap(), "");
        let original_cards = build_import(&records, &mapping);
        let rebuilt_cards = build_import(&records, &rebuilt);
        assert_eq!(original_cards.cards.len(), rebuilt_cards.cards.len());
        let mut original_tags = original_cards.cards[0].types.clone();
        let mut rebuilt_tags = rebuilt_cards.cards[0].types.clone();
        original_tags.sort();
        rebuilt_tags.sort();
        assert_eq!(original_tags, rebuilt_tags);
        assert_eq!(original_cards.cards[0].set_id, rebuilt_cards.cards[0].set_id);
        assert_eq!(original_cards.image_jobs, rebuilt_cards.image_jobs);
        assert_eq!(original_cards.cards[0].types, ["Type|Asset", "Faction|Seeker", "Traits|Item", "Traits|Tool"]);
        assert_eq!(table.rows[0].path, "code", "rows follow the order of the source");
    }

    #[test]
    fn what_the_table_cannot_show_is_carried_through() {
        let fields = fields_of(r#"[{"name": "A", "imagesrc": "http://x/a/b.png"}]"#);
        let mapping = ImportMapping {
            mappings: vec![
                FieldMapping::new(SourceValue::Field("name".into()), Target::Title)
                    .with_transform(Transform::TitleCase)
                    .with_transform(Transform::Trim),
                FieldMapping::new(SourceValue::Field("imagesrc".into()), Target::ImageFile)
                    .with_transform(Transform::TakeAfterLast("/".into())),
            ],
            ..ImportMapping::default()
        };
        let table = MappingTable::from_mapping(&fields, &mapping);
        assert_eq!(table.extras.len(), 2);
        assert_eq!(table.to_mapping("", "").mappings, mapping.mappings);
    }

    #[test]
    fn a_title_is_required_and_named_targets_need_names() {
        let fields = fields_of(r#"[{"name": "A", "kind": "x"}]"#);
        let mut table = MappingTable::from_mapping(&fields, &ImportMapping::default());
        assert_eq!(table.problem(), Some("Choose which field is the card title."));
        assert_eq!((table.rows[0].path.as_str(), table.rows[1].path.as_str()), ("name", "kind"));
        table.rows[0].choice = TargetChoice::Title;
        assert_eq!(table.problem(), None);
        table.rows[1].choice = TargetChoice::Tag;
        assert_eq!(table.problem(), Some("A tag group or field needs a name."));
        table.rows[1].name = table.rows[1].default_name_for(TargetChoice::Tag);
        assert_eq!(table.rows[1].name, "Kind");
        assert_eq!(table.problem(), None);
    }
}
