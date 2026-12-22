//! Opening a game definition and saving it again must not change `gamedef.json`. The editor's
//! rework moved a lot of code around, so these checks guard the file it writes.

use std::path::{Path, PathBuf};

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

/// Loads `source_json`, writes it to a new temporary folder, and returns the two files' text.
fn load_and_save(source_json: &Path, source_folder: &Path, name: &str) -> (String, String) {
    let game = load_game_definition_file(source_json.to_str().unwrap(), source_folder.to_str().unwrap()).unwrap();
    let destination = temporary_folder(name);
    write_game_definition(destination.to_str().unwrap(), &game).unwrap();
    let written = std::fs::read_to_string(destination.join("gamedef.json")).unwrap();
    let original = std::fs::read_to_string(source_json).unwrap();
    let _ = std::fs::remove_dir_all(&destination);
    (original, written)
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

/// Every folder game in a library, opened and saved to a temporary folder: the written file must
/// equal the original. Reads the library, never writes to it. Run with
/// `cargo test -p gametable --test gamedef_roundtrip -- --ignored --nocapture`; the library is
/// `GAMETABLE_ROUNDTRIP_LIBRARY`, default `D:\CardfluxLibrary\game_library`.
#[test]
#[ignore = "reads a real game library"]
fn real_games_save_back_unchanged() {
    let library =
        std::env::var("GAMETABLE_ROUNDTRIP_LIBRARY").unwrap_or_else(|_| r"D:\CardfluxLibrary\game_library".to_string());
    let Ok(entries) = std::fs::read_dir(&library) else {
        println!("No library at {library}; nothing checked.");
        return;
    };
    let mut checked = 0;
    let mut differing = Vec::new();
    for entry in entries.flatten().filter(|entry| entry.path().is_dir()) {
        let folder = entry.path();
        let Some(json_path) = find_game_definition_file(folder.to_str().unwrap()) else { continue };
        let (original, written) = load_and_save(Path::new(&json_path), &folder, &entry.file_name().to_string_lossy());
        checked += 1;
        if original != written {
            differing.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    println!("Checked {checked} games; {} differ: {differing:?}", differing.len());
    assert!(differing.is_empty(), "these games changed when saved unchanged: {differing:?}");
}
