//! Autosave recovery: while a game has unsaved edits, the editor keeps a draft of it in the app's
//! save folder (never in the game's own folder). A normal exit, Save or Discard deletes the draft,
//! so one that is still there at the next open means the editor stopped unexpectedly, and the
//! editor offers to restore it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gametable_core::json;
use gametable_core::models::GameDefinition;

const DRAFTS_FOLDER: &str = "gde_drafts";

/// A stable short name for a game folder's draft (FNV-1a of the path, so it doesn't change
/// between runs or compiler versions).
fn draft_file_name(game_folder_path: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in game_folder_path.trim_end_matches(['/', '\\']).to_lowercase().replace('\\', "/").bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}.json")
}

pub fn draft_path(save_folder: &Path, game_folder_path: &str) -> PathBuf {
    save_folder.join(DRAFTS_FOLDER).join(draft_file_name(game_folder_path))
}

/// Writes the draft for a game folder.
pub fn write_draft(save_folder: &Path, game_folder_path: &str, game: &GameDefinition) -> Result<(), String> {
    let path = draft_path(save_folder, game_folder_path);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let text = json::encode_indented(&game.to_json()).map_err(|error| error.to_string())?;
    // Written beside the draft first, so a crash mid-write can't leave half a draft behind.
    let partial = path.with_extension("partial");
    std::fs::write(&partial, text).map_err(|error| error.to_string())?;
    std::fs::rename(&partial, &path).map_err(|error| error.to_string())
}

/// A draft found for a game folder.
pub struct Draft {
    pub game: GameDefinition,
    /// How long ago it was written.
    pub age: Duration,
}

/// The draft for a game folder, if there is a readable one.
pub fn read_draft(save_folder: &Path, game_folder_path: &str) -> Option<Draft> {
    let path = draft_path(save_folder, game_folder_path);
    let bytes = std::fs::read(&path).ok()?;
    let raw = json::decode_bytes(&bytes).ok()?;
    let mut game = GameDefinition::from_json(&raw).ok()?;
    game.folder_path = Some(game_folder_path.to_string());
    let age = std::fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .unwrap_or_default();
    Some(Draft { game, age })
}

pub fn delete_draft(save_folder: &Path, game_folder_path: &str) {
    let _ = std::fs::remove_file(draft_path(save_folder, game_folder_path));
}

/// "5 minutes ago", "2 hours ago", "3 days ago".
pub fn age_text(age: Duration) -> String {
    let minutes = age.as_secs() / 60;
    let (count, unit) = match minutes {
        0 => return "moments ago".to_string(),
        1..=59 => (minutes, "minute"),
        60..=1439 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("gametable_autosave_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_written_draft_reads_back_and_can_be_deleted() {
        let save_folder = temporary_folder("roundtrip");
        let game = GameDefinition::new("game", "Edited Name");
        write_draft(&save_folder, "C:/games/one", &game).unwrap();
        let draft = read_draft(&save_folder, "C:/games/one").expect("a draft");
        assert_eq!(draft.game.name, "Edited Name");
        assert!(read_draft(&save_folder, "C:/games/two").is_none());
        delete_draft(&save_folder, "C:/games/one");
        assert!(read_draft(&save_folder, "C:/games/one").is_none());
        let _ = std::fs::remove_dir_all(&save_folder);
    }

    #[test]
    fn the_same_folder_spelled_differently_shares_a_draft() {
        assert_eq!(draft_file_name("C:\\Games\\One\\"), draft_file_name("c:/games/one"));
        assert_ne!(draft_file_name("C:/games/one"), draft_file_name("C:/games/two"));
    }

    #[test]
    fn ages_read_in_the_largest_unit() {
        assert_eq!(age_text(Duration::from_secs(10)), "moments ago");
        assert_eq!(age_text(Duration::from_secs(60)), "1 minute ago");
        assert_eq!(age_text(Duration::from_secs(3 * 3600)), "3 hours ago");
        assert_eq!(age_text(Duration::from_secs(2 * 86400)), "2 days ago");
    }
}
