//! How a source's fields become card data: each mapping reads one source value (a field, or a template
//! such as `{set_code}{position}`), runs it through transforms, and sends it to a target on the card.
//! A whole mapping can be saved to JSON and loaded again, so re-importing next month's data is one click.

use crate::json::{JsonObject, JsonValue};

use super::scan::{Record, value_text};

/// Where a mapping reads its value from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceValue {
    /// One field of the record, by path (see `scan`).
    Field(String),
    /// Text with `{path}` placeholders: `"{set_code}{position}"`. A placeholder with no value is left empty;
    /// when every placeholder is empty there is no value at all.
    Template(String),
}

/// A change made to a value on its way to the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transform {
    Trim,
    Lowercase,
    Uppercase,
    /// First Letter Of Each Word In Capitals.
    TitleCase,
    /// Everything before the first occurrence of the text (the whole value if it is absent).
    TakeBefore(String),
    /// Everything after the first occurrence of the text (nothing if it is absent).
    TakeAfter(String),
    /// Everything after the last occurrence of the text (the whole value if it is absent): a file name from a path.
    TakeAfterLast(String),
    /// Splits one text into a list at the separator; each item is trimmed and blanks are dropped.
    Split(String),
    Replace {
        from: String,
        to: String,
    },
    /// Keeps only the digits, `-` and `.`: "Cost: 3" becomes "3".
    KeepNumber,
    /// Card text without HTML: line breaks and list items become lines, tags are dropped, entities decoded.
    StripHtml,
    /// `true` when the value contains the text, else `false` (a points value "12/15" holds a "/").
    YesIfContains(String),
}

/// What a mapped value becomes on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Ignore,
    /// The card's id; what updates match on.
    Id,
    Title,
    /// The set the card belongs to (its id, which is also the set's folder name).
    SetId,
    /// The set's display name (the first one seen for each set id is used).
    SetName,
    /// Each item becomes a tag in this tag group (created if the game lacks it).
    Tag {
        group: String,
    },
    /// Adds one tag, `group|tag`, when the value is yes/true: a flag that becomes a tag.
    TagWhenYes {
        group: String,
        tag: String,
    },
    /// A typed card field with this key; the editor's Fields page then describes it.
    Field {
        key: String,
    },
    /// The file name of the card's image inside its set folder.
    ImageFile,
    /// Where to download the card's image from.
    ImageUrl,
    FreeCard,
    ScenarioCard,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldMapping {
    pub source: SourceValue,
    pub transforms: Vec<Transform>,
    pub target: Target,
}

impl FieldMapping {
    pub fn new(source: SourceValue, target: Target) -> FieldMapping {
        FieldMapping { source, transforms: Vec::new(), target }
    }

    pub fn with_transform(mut self, transform: Transform) -> FieldMapping {
        self.transforms.push(transform);
        self
    }

    /// The mapped value for one record: the items it produces (a plain value is one item; a list or a
    /// split gives several), or empty when the record has nothing for it.
    pub fn values_for(&self, record: &Record) -> Vec<String> {
        let mut items = match &self.source {
            SourceValue::Field(path) => match record.get(path) {
                Some(JsonValue::Array(list)) => list.iter().filter_map(value_text).collect(),
                Some(value) => value_text(value).into_iter().collect(),
                None => Vec::new(),
            },
            SourceValue::Template(template) => expand_template(template, record).into_iter().collect(),
        };
        for transform in &self.transforms {
            items = apply_transform(transform, items);
        }
        items.retain(|item| !item.trim().is_empty());
        items
    }

    /// The value as one piece of text (several items joined with ", "), or `None` for no value.
    pub fn text_for(&self, record: &Record) -> Option<String> {
        let items = self.values_for(record);
        if items.is_empty() { None } else { Some(items.join(", ")) }
    }
}

fn apply_transform(transform: &Transform, items: Vec<String>) -> Vec<String> {
    if let Transform::Split(separator) = transform {
        if separator.is_empty() {
            return items;
        }
        return items
            .iter()
            .flat_map(|item| item.split(separator.as_str()))
            .map(|part| part.trim().to_string())
            .filter(|part| !part.is_empty())
            .collect();
    }
    items.into_iter().map(|item| apply_to_text(transform, &item)).collect()
}

fn apply_to_text(transform: &Transform, text: &str) -> String {
    match transform {
        Transform::Trim => text.trim().to_string(),
        Transform::Lowercase => text.to_lowercase(),
        Transform::Uppercase => text.to_uppercase(),
        Transform::TitleCase => title_case(text),
        Transform::TakeBefore(marker) if !marker.is_empty() => {
            text.split_once(marker.as_str()).map_or(text, |(before, _)| before).to_string()
        }
        Transform::TakeAfterLast(marker) if !marker.is_empty() => {
            text.rsplit_once(marker.as_str()).map_or(text, |(_, after)| after).to_string()
        }
        Transform::TakeAfter(marker) if !marker.is_empty() => {
            text.split_once(marker.as_str()).map_or("", |(_, after)| after).to_string()
        }
        Transform::Replace { from, to } if !from.is_empty() => text.replace(from.as_str(), to),
        Transform::KeepNumber => text.chars().filter(|c| c.is_ascii_digit() || *c == '-' || *c == '.').collect(),
        Transform::StripHtml => strip_html(text),
        Transform::YesIfContains(part) => text.contains(part.as_str()).to_string(),
        _ => text.to_string(),
    }
}

/// Text from HTML card text: `<br>` and `<li>` become lines, other tags go, `&amp;` style entities are decoded,
/// trailing spaces are trimmed from each line and the whole is trimmed.
pub fn strip_html(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            // A lone `<` is just a character.
            text.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close].trim().trim_end_matches('/').trim().to_ascii_lowercase();
        match tag.as_str() {
            "br" => text.push('\n'),
            "li" => text.push_str("\n- "),
            _ => {}
        }
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    let decoded = decode_entities(&text).replace('\u{a0}', " ");
    decoded.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

fn decode_entities(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let decoded = after.find(';').filter(|end| *end <= 8).and_then(|end| {
            let name = &after[..end];
            let character = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                _ => name
                    .strip_prefix('#')
                    .and_then(|number| match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => number.parse().ok(),
                    })
                    .and_then(char::from_u32),
            }?;
            Some((character, end))
        });
        match decoded {
            Some((character, end)) => {
                result.push(character);
                rest = &after[end + 1..];
            }
            None => {
                result.push('&');
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

fn title_case(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut at_word_start = true;
    for character in text.chars() {
        if character.is_alphanumeric() {
            if at_word_start {
                result.extend(character.to_uppercase());
            } else {
                result.extend(character.to_lowercase());
            }
            at_word_start = false;
        } else {
            result.push(character);
            at_word_start = true;
        }
    }
    result
}

/// `template` with each `{path}` replaced by the record's value; `None` when every placeholder is empty.
/// A template without placeholders is just that text.
pub fn expand_template(template: &str, record: &Record) -> Option<String> {
    let mut result = String::new();
    let mut remaining = template;
    let (mut placeholders, mut filled) = (0, 0);
    while let Some(open) = remaining.find('{') {
        let Some(close) = remaining[open..].find('}') else { break };
        result.push_str(&remaining[..open]);
        let path = &remaining[open + 1..open + close];
        placeholders += 1;
        if let Some(text) = record.text(path).filter(|text| !text.is_empty()) {
            filled += 1;
            result.push_str(&text);
        }
        remaining = &remaining[open + close + 1..];
    }
    result.push_str(remaining);
    if placeholders > 0 && filled == 0 { None } else { Some(result) }
}

/// What an update matches existing cards on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchBy {
    #[default]
    Id,
    /// The title together with the set.
    TitleAndSet,
}

/// A complete, savable description of how to read one kind of source.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportMapping {
    pub name: String,
    /// Where the list of cards is in the file (see `scan::RecordList`).
    pub record_path: String,
    pub mappings: Vec<FieldMapping>,
    pub match_by: MatchBy,
}

impl ImportMapping {
    /// The first mapping sending a value to `target`.
    pub fn first_for(&self, target: &Target) -> Option<&FieldMapping> {
        self.mappings.iter().find(|mapping| &mapping.target == target)
    }

    pub fn to_json(&self) -> JsonValue {
        let mut object = JsonObject::new();
        object.insert("name", self.name.as_str());
        object.insert("recordPath", self.record_path.as_str());
        object.insert("matchBy", if self.match_by == MatchBy::Id { "id" } else { "titleAndSet" });
        object.insert("mappings", JsonValue::Array(self.mappings.iter().map(mapping_to_json).collect()));
        JsonValue::Object(object)
    }

    pub fn from_json(value: &JsonValue) -> Result<ImportMapping, String> {
        let object = value.as_object().ok_or("An import profile is a JSON object.")?;
        let text = |key: &str| object.get(key).and_then(JsonValue::as_str).map(str::to_string);
        let mappings = match object.get("mappings") {
            Some(JsonValue::Array(items)) => items.iter().map(mapping_from_json).collect::<Result<Vec<_>, _>>()?,
            _ => Vec::new(),
        };
        let match_by = match text("matchBy").as_deref() {
            Some("titleAndSet") => MatchBy::TitleAndSet,
            _ => MatchBy::Id,
        };
        Ok(ImportMapping {
            name: text("name").unwrap_or_default(),
            record_path: text("recordPath").unwrap_or_default(),
            mappings,
            match_by,
        })
    }
}

fn mapping_to_json(mapping: &FieldMapping) -> JsonValue {
    let mut object = JsonObject::new();
    match &mapping.source {
        SourceValue::Field(path) => object.insert("field", path.as_str()),
        SourceValue::Template(template) => object.insert("template", template.as_str()),
    }
    if !mapping.transforms.is_empty() {
        object.insert("transforms", JsonValue::Array(mapping.transforms.iter().map(transform_to_json).collect()));
    }
    let (kind, detail): (&str, Option<&str>) = match &mapping.target {
        Target::Ignore => ("ignore", None),
        Target::Id => ("id", None),
        Target::Title => ("title", None),
        Target::SetId => ("setId", None),
        Target::SetName => ("setName", None),
        Target::Tag { group } => ("tag", Some(group)),
        Target::TagWhenYes { group, tag } => ("tagWhenYes", Some(&format!("{group}|{tag}"))),
        Target::Field { key } => ("field", Some(key)),
        Target::ImageFile => ("imageFile", None),
        Target::ImageUrl => ("imageUrl", None),
        Target::FreeCard => ("freeCard", None),
        Target::ScenarioCard => ("scenarioCard", None),
    };
    object.insert("target", kind);
    if let Some(detail) = detail {
        object.insert("name", detail);
    }
    JsonValue::Object(object)
}

fn mapping_from_json(value: &JsonValue) -> Result<FieldMapping, String> {
    let object = value.as_object().ok_or("A mapping is a JSON object.")?;
    let text = |key: &str| object.get(key).and_then(JsonValue::as_str).map(str::to_string);
    let source = match (text("field"), text("template")) {
        (Some(path), _) => SourceValue::Field(path),
        (None, Some(template)) => SourceValue::Template(template),
        (None, None) => return Err("A mapping needs a \"field\" or a \"template\".".to_string()),
    };
    let name = text("name").unwrap_or_default();
    let target = match text("target").as_deref() {
        Some("ignore") => Target::Ignore,
        Some("id") => Target::Id,
        Some("title") => Target::Title,
        Some("setId") => Target::SetId,
        Some("setName") => Target::SetName,
        Some("tag") => Target::Tag { group: name },
        Some("tagWhenYes") => {
            let (group, tag) = name.split_once('|').unwrap_or(("Properties", name.as_str()));
            Target::TagWhenYes { group: group.to_string(), tag: tag.to_string() }
        }
        Some("field") => Target::Field { key: name },
        Some("imageFile") => Target::ImageFile,
        Some("imageUrl") => Target::ImageUrl,
        Some("freeCard") => Target::FreeCard,
        Some("scenarioCard") => Target::ScenarioCard,
        other => return Err(format!("Unknown mapping target {other:?}.")),
    };
    let transforms = match object.get("transforms") {
        Some(JsonValue::Array(items)) => items.iter().map(transform_from_json).collect::<Result<Vec<_>, _>>()?,
        _ => Vec::new(),
    };
    Ok(FieldMapping { source, transforms, target })
}

fn transform_to_json(transform: &Transform) -> JsonValue {
    let mut object = JsonObject::new();
    let (kind, first, second): (&str, Option<&str>, Option<&str>) = match transform {
        Transform::Trim => ("trim", None, None),
        Transform::Lowercase => ("lowercase", None, None),
        Transform::Uppercase => ("uppercase", None, None),
        Transform::TitleCase => ("titleCase", None, None),
        Transform::TakeBefore(text) => ("takeBefore", Some(text), None),
        Transform::TakeAfter(text) => ("takeAfter", Some(text), None),
        Transform::TakeAfterLast(text) => ("takeAfterLast", Some(text), None),
        Transform::Split(text) => ("split", Some(text), None),
        Transform::Replace { from, to } => ("replace", Some(from), Some(to)),
        Transform::KeepNumber => ("keepNumber", None, None),
        Transform::StripHtml => ("stripHtml", None, None),
        Transform::YesIfContains(text) => ("yesIfContains", Some(text), None),
    };
    object.insert("kind", kind);
    if let Some(first) = first {
        object.insert("text", first);
    }
    if let Some(second) = second {
        object.insert("with", second);
    }
    JsonValue::Object(object)
}

fn transform_from_json(value: &JsonValue) -> Result<Transform, String> {
    let object = value.as_object().ok_or("A transform is a JSON object.")?;
    let text = |key: &str| object.get(key).and_then(JsonValue::as_str).unwrap_or("").to_string();
    Ok(match object.get("kind").and_then(JsonValue::as_str) {
        Some("trim") => Transform::Trim,
        Some("lowercase") => Transform::Lowercase,
        Some("uppercase") => Transform::Uppercase,
        Some("titleCase") => Transform::TitleCase,
        Some("takeBefore") => Transform::TakeBefore(text("text")),
        Some("takeAfter") => Transform::TakeAfter(text("text")),
        Some("takeAfterLast") => Transform::TakeAfterLast(text("text")),
        Some("split") => Transform::Split(text("text")),
        Some("replace") => Transform::Replace { from: text("text"), to: text("with") },
        Some("keepNumber") => Transform::KeepNumber,
        Some("stripHtml") => Transform::StripHtml,
        Some("yesIfContains") => Transform::YesIfContains(text("text")),
        other => return Err(format!("Unknown transform {other:?}.")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(pairs: &[(&str, JsonValue)]) -> Record {
        let mut record = Record::default();
        for (key, value) in pairs {
            record.insert((*key).to_string(), value.clone());
        }
        record
    }

    fn text(value: &str) -> JsonValue {
        JsonValue::String(value.to_string())
    }

    #[test]
    fn a_template_fills_placeholders_and_is_empty_when_none_are_known() {
        let record = record(&[("set", text("AW")), ("pos", JsonValue::Number(7.0))]);
        assert_eq!(expand_template("{set}/{pos}.jpg", &record).as_deref(), Some("AW/7.jpg"));
        assert_eq!(expand_template("{missing}.jpg", &record), None);
        assert_eq!(expand_template("{set}{missing}", &record).as_deref(), Some("AW"));
        assert_eq!(expand_template("fixed", &record).as_deref(), Some("fixed"));
    }

    #[test]
    fn transforms_change_text_and_split_into_lists() {
        let record = record(&[
            ("traits", text(" Agency. Detective.  ")),
            ("cost", text("Cost: 3")),
            ("name", text("the DARK memory")),
        ]);
        let traits = FieldMapping::new(SourceValue::Field("traits".into()), Target::Tag { group: "Trait".into() })
            .with_transform(Transform::Split(".".into()));
        assert_eq!(traits.values_for(&record), ["Agency", "Detective"]);
        let cost = FieldMapping::new(SourceValue::Field("cost".into()), Target::Field { key: "cost".into() })
            .with_transform(Transform::KeepNumber);
        assert_eq!(cost.text_for(&record).as_deref(), Some("3"));
        let name =
            FieldMapping::new(SourceValue::Field("name".into()), Target::Title).with_transform(Transform::TitleCase);
        assert_eq!(name.text_for(&record).as_deref(), Some("The Dark Memory"));
        let after = FieldMapping::new(SourceValue::Field("cost".into()), Target::Ignore)
            .with_transform(Transform::TakeAfter(": ".into()));
        assert_eq!(after.text_for(&record).as_deref(), Some("3"));
        let before = FieldMapping::new(SourceValue::Field("cost".into()), Target::Ignore)
            .with_transform(Transform::TakeBefore(":".into()));
        assert_eq!(before.text_for(&record).as_deref(), Some("Cost"));
    }

    #[test]
    fn html_card_text_becomes_plain_lines() {
        let html = "Blue <b>Character</b> only.<br/>Deal 2 &amp; <i>draw</i> 1.<ul><li>One</li><li>Two</li></ul> a&nbsp;b &#8212; &bogus; 5 < 6";
        assert_eq!(strip_html(html), "Blue Character only.\nDeal 2 & draw 1.\n- One\n- Two a b — &bogus; 5 < 6");
        assert_eq!(strip_html("  plain  "), "plain");
        let record = record(&[("points", text("12/15")), ("cost", text("3"))]);
        let elite = FieldMapping::new(SourceValue::Field("points".into()), Target::Ignore)
            .with_transform(Transform::YesIfContains("/".into()));
        assert_eq!(elite.text_for(&record).as_deref(), Some("true"));
        let no = FieldMapping::new(SourceValue::Field("cost".into()), Target::Ignore)
            .with_transform(Transform::YesIfContains("/".into()));
        assert_eq!(no.text_for(&record).as_deref(), Some("false"));
    }

    #[test]
    fn a_list_value_gives_one_item_per_entry_and_blank_items_are_dropped() {
        let record = record(&[("traits", JsonValue::Array(vec![text("A"), text(" "), text("B")]))]);
        let mapping = FieldMapping::new(SourceValue::Field("traits".into()), Target::Tag { group: "Trait".into() });
        assert_eq!(mapping.values_for(&record), ["A", "B"]);
        assert_eq!(mapping.text_for(&record).as_deref(), Some("A, B"));
        assert_eq!(mapping.text_for(&Record::default()), None);
    }

    #[test]
    fn a_mapping_survives_saving_and_loading() {
        let original = ImportMapping {
            name: "Arkham".into(),
            record_path: "sets.cards".into(),
            match_by: MatchBy::TitleAndSet,
            mappings: vec![
                FieldMapping::new(SourceValue::Field("code".into()), Target::Id),
                FieldMapping::new(SourceValue::Template("{^code}/{code}.jpg".into()), Target::ImageUrl),
                FieldMapping::new(SourceValue::Field("traits".into()), Target::Tag { group: "Trait".into() })
                    .with_transform(Transform::Split(".".into()))
                    .with_transform(Transform::Replace { from: "x".into(), to: "y".into() }),
                FieldMapping::new(SourceValue::Field("cost".into()), Target::Field { key: "cost".into() }),
            ],
        };
        let written = crate::json::encode_indented(&original.to_json()).unwrap();
        let reloaded = ImportMapping::from_json(&crate::json::decode(&written).unwrap()).unwrap();
        assert_eq!(reloaded, original);
        assert!(ImportMapping::from_json(&JsonValue::Null).is_err());
    }
}
