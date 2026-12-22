//! Runs the importer on real source files from the game library (read only) and compares the result with
//! the game the hand-written generator made from the same file. Ignored by default: it needs the library.
//!
//! ```text
//! cargo test -p gametable --test import_real_games -- --ignored --nocapture
//! ```

use std::collections::BTreeSet;

use gametable_core::import::{build_import, extract_records, parse_source, recognize_preset, summarize_fields};
use gametable_core::json::decode;
use gametable_core::models::GameDefinition;

const LIBRARY: &str = "D:/CardfluxLibrary/game_library";

#[test]
#[ignore = "needs the real game library"]
fn the_destiny_preset_reproduces_what_the_generator_made() {
    let folder = format!("{LIBRARY}/swdestiny");
    let Ok(source_text) = std::fs::read_to_string(format!("{folder}/cards.json")) else {
        eprintln!("no cards.json in {folder}; skipping");
        return;
    };
    let root = parse_source(&source_text).expect("cards.json reads");
    let records = extract_records(&root, "");
    let fields = summarize_fields(&records);
    let preset = recognize_preset(&fields).expect("the Destiny shape is recognised");
    assert!(preset.name.starts_with("Star Wars Destiny"), "recognised as {}", preset.name);
    let output = build_import(&records, &preset.mapping());

    let generated = GameDefinition::from_json(
        &decode(&std::fs::read_to_string(format!("{folder}/gamedef.json")).unwrap()).unwrap(),
    )
    .expect("the generated game reads");
    println!("imported {} cards, the generator made {}", output.cards.len(), generated.cards().len());
    // The generated game is from an older cards.json, so the import may have more cards, never fewer.
    let imported_ids: BTreeSet<&str> = output.cards.iter().map(|card| card.id.as_str()).collect();
    let lost: Vec<&str> =
        generated.cards().iter().map(|card| card.id.as_str()).filter(|id| !imported_ids.contains(id)).collect();
    assert!(lost.is_empty(), "cards the import lost: {lost:?}");
    let only_in_import = output.cards.len() - generated.cards().len();
    println!("{only_in_import} cards are only in the newer cards.json");

    let tag_groups_compared = ["Type", "Color", "Affiliation", "Rarity", "Subtype", "Properties"];
    let (mut tag_mismatches, mut set_mismatches, mut image_mismatches, mut extra_mismatches) = (0, 0, 0, 0);
    let mut examples: Vec<String> = Vec::new();
    let mut mismatches_by_key: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for imported in output.cards.iter() {
        let Some(made) = generated.cards().iter().find(|card| card.id == imported.id) else { continue };
        let tags_of = |card: &gametable_core::models::CardDefinition| -> BTreeSet<String> {
            card.types
                .iter()
                .filter(|entry| tag_groups_compared.iter().any(|group| entry.starts_with(&format!("{group}|"))))
                .cloned()
                .collect()
        };
        if tags_of(imported) != tags_of(made) {
            tag_mismatches += 1;
            if examples.len() < 5 {
                examples.push(format!("{}: tags {:?} vs {:?}", imported.id, tags_of(imported), tags_of(made)));
            }
        }
        if imported.set_id != made.set_id {
            set_mismatches += 1;
        }
        // The generated game may have had its images converted to WebP afterwards, so compare the names without extensions.
        let stem = |path: &Option<String>| {
            path.as_deref().map(|path| path.rsplit_once('.').map_or(path, |(stem, _)| stem).to_string())
        };
        if stem(&imported.image_path) != stem(&made.image_path) {
            image_mismatches += 1;
            if examples.len() < 5 {
                examples.push(format!("{}: image {:?} vs {:?}", imported.id, imported.image_path, made.image_path));
            }
        }
        for (key, value) in imported.extra_fields.iter() {
            let ours = value.as_str().unwrap_or_default();
            let theirs = made.extra_fields.get(key).and_then(|value| value.as_str()).unwrap_or_default();
            if ours != theirs {
                extra_mismatches += 1;
                *mismatches_by_key.entry(key.clone()).or_insert(0usize) += 1;
                if examples.len() < 12 {
                    examples.push(format!("{}: {key} {ours:?} vs {theirs:?}", imported.id));
                }
            }
        }
    }
    for example in &examples {
        println!("{example}");
    }
    println!("extra value mismatches by key: {mismatches_by_key:?}");
    println!(
        "mismatches: tags {tag_mismatches}, sets {set_mismatches}, images {image_mismatches}, extra values {extra_mismatches}"
    );
    assert_eq!(set_mismatches, 0);
    assert_eq!(tag_mismatches, 0);
    // Known differences: the generator renamed the three cards that share one image (13005A to C) after
    // their shared file, and Python splits text at U+0085 where the importer keeps the character (20067's flavor).
    assert!(image_mismatches <= 3, "image names that differ: {image_mismatches}");
    assert!(extra_mismatches <= 1, "extra values that differ: {extra_mismatches}");
}

#[test]
#[ignore = "needs the real game library"]
fn the_middle_earth_file_is_found_recognised_and_imported() {
    let path = format!("{LIBRARY}/METW TEST/cards.json");
    let Ok(source_text) = std::fs::read_to_string(&path) else {
        eprintln!("no {path}; skipping");
        return;
    };
    let root = parse_source(&source_text).expect("cards.json reads");
    let lists = gametable_core::import::find_record_lists(&root);
    println!("record lists: {lists:?}");
    assert_eq!(lists[0].path, "cards", "the cards are found even though they sit in tables keyed by id");
    let records = extract_records(&root, &lists[0].path);
    let fields = summarize_fields(&records);
    let preset = recognize_preset(&fields).expect("the Middle-earth shape is recognised");
    println!("recognised as {}", preset.name);
    let mapping = preset.mapping_for(&fields);
    let output = build_import(&records, &mapping);
    println!(
        "{} cards in {} sets, {} tag groups, {} fields, {} image jobs, {} warnings",
        output.cards.len(),
        output.sets.len(),
        output.tag_groups.len(),
        output.fields.len(),
        output.image_jobs.len(),
        output.warnings.len()
    );
    for warning in output.warnings.iter().take(5) {
        println!("warning: {:?} {}", warning.record_number, warning.message);
    }
    for group in &output.tag_groups {
        println!("tag group {}: {} tags", group.name, group.tags.len());
    }
    println!("first card: {:?}", output.cards.first());
    println!("first image job: {:?}", output.image_jobs.first());
    assert_eq!(output.cards.len(), records.len(), "every record becomes a card");
    assert!(output.warnings.is_empty(), "no warnings: {:?}", output.warnings.first());
    assert!(output.cards.iter().all(|card| !card.card_title.is_empty() && card.set_id.is_some()));
    assert!(output.image_jobs.iter().all(|job| job.url.starts_with("https://") && !job.url.contains(' ')));
    // The guesser alone should also get title, set and images right.
    let guessed = build_import(&records, &gametable_core::import::suggest_mapping(&fields, &lists[0].path));
    assert_eq!(guessed.cards.len(), records.len());
    assert!(guessed.cards.iter().all(|card| !card.card_title.is_empty()));
    assert_eq!(guessed.image_jobs.len(), output.image_jobs.len());
}
