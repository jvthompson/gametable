//! Reading and writing a game's files (game format 2; see [`gametable_core::game_format`]).
//!
//! Reading takes the path of a `gamedef.json` (loose, or inside a `.gamedef` package) and gives the game's
//! single-document JSON, whichever format the game is in. Writing cuts a game into its files, writes only
//! those whose contents changed, removes the ones the game no longer has, and, the first time a format 1
//! game is saved, keeps its old `gamedef.json` as `gamedef.v1.json.bak`.

use std::collections::HashSet;
use std::path::Path;

use gametable_core::game_format::{
    FORMAT_1_BACKUP_FILE_NAME, MANIFEST_FILE_NAME, assemble_game, format_version, is_safe_relative_path, listed_files,
    split_game_after,
};
use gametable_core::json::{self, JsonValue};
use gametable_core::models::GameDefinition;

use super::file_system::{join_path, parent_folder};
use super::game_files;
use super::game_package::TEMPORARY_FILE_SUFFIX;

/// The game's JSON as one document, read from the `gamedef.json` at `manifest_path` and the files beside
/// it that a format 2 game keeps its cards and scenarios in.
pub fn read_game_json(manifest_path: &str) -> Result<JsonValue, String> {
    let bytes = game_files::read(manifest_path).map_err(|error| format!("{manifest_path}: {error}"))?;
    let manifest = json::decode_bytes(&bytes).map_err(|error| error.to_string())?;
    let game_folder = parent_folder(manifest_path);
    assemble_game(manifest, &mut |relative_path| {
        game_files::read(&join_path(&[&game_folder, relative_path])).map_err(|error| error.to_string())
    })
}

/// The game stored at `manifest_path`, with `folder_path` as its folder.
pub fn read_game(manifest_path: &str) -> Result<GameDefinition, String> {
    let raw = read_game_json(manifest_path)?;
    GameDefinition::from_json(&raw).map_err(|error| error.to_string())
}

/// What a save did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveReport {
    pub files_written: usize,
    pub files_unchanged: usize,
    pub files_removed: usize,
    /// The folder held a format 1 game, now converted; its old file is kept as a backup.
    pub converted_from_format_1: bool,
}

/// Writes the game into `folder_path` in format 2.
pub fn write_game(folder_path: &str, game: &GameDefinition) -> Result<SaveReport, String> {
    std::fs::create_dir_all(folder_path).map_err(|error| error.to_string())?;
    let manifest_path = join_path(&[folder_path, MANIFEST_FILE_NAME]);
    let previous_manifest = std::fs::read(&manifest_path).ok().and_then(|bytes| json::decode_bytes(&bytes).ok());
    let mut report = SaveReport::default();

    if previous_manifest.as_ref().is_some_and(|previous| format_version(previous) < 2) {
        report.converted_from_format_1 = true;
        let backup_path = join_path(&[folder_path, FORMAT_1_BACKUP_FILE_NAME]);
        if !Path::new(&backup_path).exists() {
            std::fs::copy(&manifest_path, &backup_path)
                .map_err(|error| format!("Could not keep a copy of the old gamedef.json: {error}"))?;
        }
    }

    // The manifest goes last: if a save is cut short, the old manifest still points at files that exist.
    let split = split_game_after(&game.to_json(), previous_manifest.as_ref());
    let wanted: HashSet<&str> = split.files.iter().map(|file| file.path.as_str()).collect();
    for file in split.files.iter().skip(1).chain(split.files.first()) {
        let text = json::encode_indented(&file.contents).map_err(|error| error.to_string())?;
        let path = join_path(&[folder_path, &file.path]);
        if std::fs::read(&path).is_ok_and(|existing| existing == text.as_bytes()) {
            report.files_unchanged += 1;
            continue;
        }
        write_atomically(&path, text.as_bytes())?;
        report.files_written += 1;
    }

    for stale in previous_manifest.as_ref().map(listed_files).unwrap_or_default() {
        if wanted.contains(stale.as_str()) || !is_safe_relative_path(&stale) {
            continue;
        }
        let path = join_path(&[folder_path, &stale]);
        if std::fs::remove_file(&path).is_ok() {
            report.files_removed += 1;
            // A folder that only held the file goes with it; one that still has art stays.
            let _ = std::fs::remove_dir(parent_folder(&path));
        }
    }
    Ok(report)
}

fn write_atomically(path: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = Path::new(path).parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("{path}: {error}"))?;
    }
    let temporary = format!("{path}{TEMPORARY_FILE_SUFFIX}");
    std::fs::write(&temporary, bytes).map_err(|error| format!("{path}: {error}"))?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!("{path}: {error}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::models::{CardDefinition, GameSet, Scenario, TagGroup};

    fn scratch_folder(name: &str) -> String {
        let folder =
            std::env::temp_dir().join(format!("gametable-game-folder-{name}-{}", gametable_core::uuid::new_v4_uuid()));
        std::fs::create_dir_all(&folder).unwrap();
        folder.to_string_lossy().to_string()
    }

    fn sample_game() -> GameDefinition {
        let mut game = GameDefinition::new("g", "G");
        game.sets = vec![GameSet { id: "a".into(), name: "Alpha".into(), ..GameSet::default() }];
        *game.cards_mut() = vec![
            CardDefinition { set_id: Some("a".into()), ..CardDefinition::new("a1", "One") },
            CardDefinition { set_id: Some("a".into()), ..CardDefinition::new("a2", "Two") },
        ]
        .into();
        game.has_scenarios = true;
        game.scenarios = vec![Scenario::new("s1", "First")];
        game
    }

    #[test]
    fn a_game_is_saved_as_files_and_read_back_equal() {
        let folder = scratch_folder("roundtrip");
        let game = sample_game();
        let report = write_game(&folder, &game).unwrap();
        assert_eq!(report.files_written, 3);
        assert!(!report.converted_from_format_1);
        for name in ["gamedef.json", "a/cards.json", "_scenarios/s1.json"] {
            assert!(Path::new(&folder).join(name).is_file(), "{name}");
        }
        let manifest_text = std::fs::read_to_string(Path::new(&folder).join("gamedef.json")).unwrap();
        assert!(manifest_text.contains("\"formatVersion\": 2") && !manifest_text.contains("One"));
        let mut reloaded = read_game(&join_path(&[&folder, "gamedef.json"])).unwrap();
        assert_eq!(reloaded.cards().len(), 2);
        reloaded.folder_path = game.folder_path.clone();
        assert_eq!(reloaded, game);
    }

    #[test]
    fn only_changed_files_are_written_and_dropped_ones_are_removed() {
        let folder = scratch_folder("changes");
        let mut game = sample_game();
        write_game(&folder, &game).unwrap();
        assert_eq!(write_game(&folder, &game).unwrap(), SaveReport { files_unchanged: 3, ..SaveReport::default() });

        game.cards_mut().get_mut(1).unwrap().card_title = "Deux".to_string();
        let report = write_game(&folder, &game).unwrap();
        assert_eq!((report.files_written, report.files_unchanged), (1, 2), "only the set's cards changed");

        game.scenarios.clear();
        game.has_scenarios = false;
        std::fs::write(Path::new(&folder).join("a").join("art.png"), b"png").unwrap();
        let report = write_game(&folder, &game).unwrap();
        assert_eq!(report.files_removed, 1);
        assert!(!Path::new(&folder).join("_scenarios").exists(), "an emptied folder goes with its file");

        game.sets.clear();
        game.cards_mut().clear();
        write_game(&folder, &game).unwrap();
        assert!(!Path::new(&folder).join("a").join("cards.json").exists());
        assert!(Path::new(&folder).join("a").join("art.png").exists(), "art is never touched");
    }

    #[test]
    fn renaming_a_tag_group_rewrites_only_the_manifest() {
        let folder = scratch_folder("tag-rename");
        let mut game = sample_game();
        game.tag_groups =
            vec![TagGroup { id: "g1".into(), name: "Rarity".into(), tags: vec!["Common".into(), "Rare".into()] }];
        game.cards_mut().get_mut(0).unwrap().types = vec!["Rarity|Rare".into()];
        write_game(&folder, &game).unwrap();
        let cards_text = std::fs::read_to_string(Path::new(&folder).join("a").join("cards.json")).unwrap();
        assert!(!cards_text.contains("Rarity"), "the card holds the tag's id, not its text: {cards_text}");

        // What the editor does when the group is renamed: the group and every card using it change.
        game.tag_groups[0].name = "Scarcity".into();
        game.cards_mut().get_mut(0).unwrap().types = vec!["Scarcity|Rare".into()];
        let report = write_game(&folder, &game).unwrap();
        assert_eq!((report.files_written, report.files_unchanged), (1, 2), "only gamedef.json changed");
        let reloaded = read_game(&join_path(&[&folder, "gamedef.json"])).unwrap();
        assert_eq!(reloaded.cards()[0].types, ["Scarcity|Rare"]);
        assert_eq!(reloaded.tag_groups[0].name, "Scarcity");
    }

    #[test]
    fn a_format_1_game_is_converted_with_a_backup_that_is_kept() {
        let folder = scratch_folder("convert");
        let game = sample_game();
        let old_text = json::encode_indented(&game.to_json()).unwrap();
        std::fs::write(Path::new(&folder).join("gamedef.json"), &old_text).unwrap();

        let manifest_path = join_path(&[&folder, "gamedef.json"]);
        assert_eq!(read_game(&manifest_path).unwrap().cards().len(), 2, "format 1 is still read");
        let report = write_game(&folder, &game).unwrap();
        assert!(report.converted_from_format_1);
        let backup = Path::new(&folder).join("gamedef.v1.json.bak");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), old_text);
        assert_eq!(read_game(&manifest_path).unwrap().cards().len(), 2);

        // Saving again neither converts nor touches the backup.
        let report = write_game(&folder, &game).unwrap();
        assert!(!report.converted_from_format_1);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), old_text);
    }
}
