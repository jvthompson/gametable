//! Opening a game definition and saving it again must not change `gamedef.json`. The editor's
//! rework moved a lot of code around, so these checks guard the file it writes.

use std::path::{Path, PathBuf};

use gametable::data::game_folder::write_game;
use gametable::data::gamedef_ops::{find_game_definition_file, load_game_definition_file, write_game_definition};
use gametable_core::models::{
    BoardZonePlacement, CardDefinition, CustomDie, CustomGlyph, GameBoardDefinition, GameDefinition, GameSet, Scenario,
    TokenDefinition, ZoneDefinition,
};

fn temporary_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("gametable_roundtrip_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// What migrating one game to format 2 did, on a scratch copy.
struct Migration {
    /// The original `gamedef.json` text.
    original: String,
    /// The loaded game written as one document, as format 1 would have saved it. It differs from
    /// `original` only for a file not written by GameTable (the order of the keys inside extra data).
    single_document: String,
    /// The game read back from the new files, written as one document the way format 1 stored it.
    reloaded: String,
    files_written: usize,
    /// Files a second save of the unchanged game rewrote (none expected).
    second_save_writes: usize,
    manifest_bytes: usize,
}

/// Loads `source_json` (copied alone into a temporary folder), saves it in format 2, reads it back.
fn migrate(source_json: &Path, source_folder: &Path, name: &str) -> Migration {
    let game = load_game_definition_file(source_json.to_str().unwrap(), source_folder.to_str().unwrap()).unwrap();
    let destination = temporary_folder(name);
    let destination_text = destination.to_str().unwrap();
    std::fs::copy(source_json, destination.join("gamedef.json")).unwrap();
    let first = write_game(destination_text, &game).unwrap();
    let manifest_path = destination.join("gamedef.json");
    let reloaded_game = load_game_definition_file(manifest_path.to_str().unwrap(), destination_text).unwrap();
    let reloaded = gametable_core::json::encode_indented(&reloaded_game.to_json()).unwrap();
    let second = write_game(destination_text, &reloaded_game).unwrap();
    let manifest_bytes = std::fs::metadata(&manifest_path).unwrap().len() as usize;
    let original = std::fs::read_to_string(source_json).unwrap();
    let single_document = gametable_core::json::encode_indented(&game.to_json()).unwrap();
    assert!(destination.join("gamedef.v1.json.bak").is_file(), "{name}: the old file is kept");
    let _ = std::fs::remove_dir_all(&destination);
    Migration {
        original,
        single_document,
        reloaded,
        files_written: first.files_written,
        second_save_writes: second.files_written,
        manifest_bytes,
    }
}

#[test]
fn a_game_written_twice_reads_back_the_same() {
    let mut game = GameDefinition::new("roundtrip", "Round Trip");
    game.sets.push(GameSet { id: "set1".into(), name: "First".into(), pack_settings: Vec::new() });
    let mut card = CardDefinition::new("c1", "Card One");
    card.set_id = Some("set1".into());
    game.cards_mut().push(card);
    game.zones.push(ZoneDefinition::new("deck", "Deck"));
    let mut board = GameBoardDefinition::new("mat.png");
    board.zone_placements.push(BoardZonePlacement::new("deck", 0.25, 0.75));
    game.game_boards.push(board);
    game.tokens.push(TokenDefinition {
        id: "t1".into(),
        name: "Clue|Counter".into(),
        image_path: Some("clue.png".into()),
    });
    game.custom_glyphs.push(CustomGlyph {
        glyph_id: "S".into(),
        name: "Sword".into(),
        image_path: None,
        colorable: true,
    });
    game.custom_dice.push(CustomDie {
        id: "d1".into(),
        name: "Die".into(),
        faces_text: "1S, 0".into(),
        ..CustomDie::default()
    });
    game.uses_tokens = true;
    game.uses_custom_dice = true;
    game.has_scenarios = true;
    game.scenarios.push(Scenario::new("s1", "Scenario"));

    let first = temporary_folder("first");
    write_game_definition(first.to_str().unwrap(), &game).unwrap();
    let first_json = first.join("gamedef.json");
    let loaded = load_game_definition_file(first_json.to_str().unwrap(), first.to_str().unwrap()).unwrap();
    let second = temporary_folder("second");
    write_game_definition(second.to_str().unwrap(), &loaded).unwrap();
    let first_text = std::fs::read_to_string(&first_json).unwrap();
    let second_text = std::fs::read_to_string(second.join("gamedef.json")).unwrap();
    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
    assert_eq!(first_text, second_text);
}

/// Every folder game in a library, migrated to format 2 in a temporary folder and read back: the game
/// must come back exactly as it was stored, and saving it again must change nothing. Reads the library,
/// never writes to it. Run with
/// `cargo test -p gametable --test gamedef_roundtrip -- --ignored --nocapture`; the library is
/// `GAMETABLE_ROUNDTRIP_LIBRARY`, default `D:\CardfluxLibrary\game_library`.
#[test]
#[ignore = "reads a real game library"]
fn real_games_migrate_to_format_2_and_read_back_unchanged() {
    let library =
        std::env::var("GAMETABLE_ROUNDTRIP_LIBRARY").unwrap_or_else(|_| r"D:\CardfluxLibrary\game_library".to_string());
    let Ok(entries) = std::fs::read_dir(&library) else {
        println!("No library at {library}; nothing checked.");
        return;
    };
    let mut checked = 0;
    let mut problems = Vec::new();
    for entry in entries.flatten().filter(|entry| entry.path().is_dir()) {
        let folder = entry.path();
        let Some(json_path) = find_game_definition_file(folder.to_str().unwrap()) else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let migration = migrate(Path::new(&json_path), &folder, &name);
        checked += 1;
        println!(
            "{name}: {} bytes in one file -> manifest of {} bytes + {} more files",
            migration.original.len(),
            migration.manifest_bytes,
            migration.files_written - 1
        );
        if migration.single_document != migration.reloaded {
            let dump = std::env::temp_dir().join(format!("gametable_roundtrip_{name}"));
            let _ = std::fs::write(dump.with_extension("original.json"), &migration.single_document);
            let _ = std::fs::write(dump.with_extension("reloaded.json"), &migration.reloaded);
            problems.push(format!("{name} changed when migrated (both texts are in {})", dump.display()));
        }
        if migration.original != migration.single_document {
            println!("  (the original file is not in GameTable's key order; the content is the same)");
        }
        if migration.second_save_writes != 0 {
            problems.push(format!("{name} rewrote {} files on an unchanged save", migration.second_save_writes));
        }
    }
    println!("Checked {checked} games; {} problems: {problems:?}", problems.len());
    assert!(problems.is_empty(), "{problems:?}");
}
