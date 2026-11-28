//! A plain-text log of how the lobby server's game list reaches this client, written to
//! `<save folder>/server_diagnostics.log` and echoed to stderr. GameTable addition (no original
//! counterpart), added to track down an intermittent empty game list ("This server doesn't have
//! any games yet.") seen on a Linux client while the server had games installed.
//!
//! The log records connecting, each message that carries a game list and what was parsed from
//! it, lines that arrived but could not be decoded, losing the connection, and every time the
//! lobby tells the player there are no games.

use std::io::Write;
use std::path::Path;

use gametable_core::json::JsonValue;

/// The log's file name inside the save folder.
pub const SERVER_DIAGNOSTICS_LOG_FILE_NAME: &str = "server_diagnostics.log";
/// The previous log, kept when the current one grows past [`MAX_LOG_FILE_BYTES`].
const PREVIOUS_LOG_FILE_NAME: &str = "server_diagnostics.old.log";
/// Size at which the log starts over (the previous one is kept beside it).
const MAX_LOG_FILE_BYTES: u64 = 1024 * 1024;

/// Appends one timestamped line to the diagnostics log (and stderr). Failures to write are
/// ignored: diagnostics must never get in the way of the app.
pub fn write_server_diagnostic(save_folder: &Path, text: &str) {
    let line = format!("{} [{} {}] {text}\n", current_date_time_label(), std::env::consts::OS, app_version_label());
    eprint!("server diagnostics: {line}");
    let log_path = save_folder.join(SERVER_DIAGNOSTICS_LOG_FILE_NAME);
    let log_is_full = std::fs::metadata(&log_path).is_ok_and(|metadata| metadata.len() > MAX_LOG_FILE_BYTES);
    if log_is_full {
        let _ = std::fs::rename(&log_path, save_folder.join(PREVIOUS_LOG_FILE_NAME));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Describes a payload's `games` field: how many entries it held, or what was there instead.
pub fn describe_games_field(payload: &JsonValue) -> String {
    match payload.get("games") {
        None => "missing".to_string(),
        Some(JsonValue::Array(games)) => {
            let game_ids: Vec<&str> =
                games.iter().map(|game| game.get("id").and_then(JsonValue::as_str).unwrap_or("?")).collect();
            format!("{} game(s) [{}]", games.len(), game_ids.join(", "))
        }
        Some(JsonValue::Null) => "null".to_string(),
        Some(_) => "not a list".to_string(),
    }
}

/// A received line the protocol decoder skipped: its size, why, and how it starts.
pub fn describe_undecodable_line(line: &str) -> String {
    const SHOWN_CHARACTERS: usize = 120;
    let reason = match gametable_core::json::decode(line) {
        Err(error) => error.to_string(),
        Ok(_) => "no string \"type\" field".to_string(),
    };
    let start: String = line.chars().take(SHOWN_CHARACTERS).collect();
    format!("{} bytes, {reason}; starts with: {start}", line.len())
}

fn app_version_label() -> String {
    format!("v{}+{}", crate::version::VERSION_NAME, crate::version::BUILD)
}

/// The local date and time, `YYYY-MM-DD HH:MM:SS`.
fn current_date_time_label() -> String {
    use sdl3::sys::time::{SDL_DateTime, SDL_TimeToDateTime};
    let nanoseconds_since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as i64)
        .unwrap_or(0);
    let mut date_time = SDL_DateTime::default();
    if unsafe { SDL_TimeToDateTime(nanoseconds_since_epoch, &mut date_time, true) } {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            date_time.year, date_time.month, date_time.day, date_time.hour, date_time.minute, date_time.second
        )
    } else {
        format!("unix {}", nanoseconds_since_epoch / 1_000_000_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::json::JsonObject;

    #[test]
    fn games_field_descriptions() {
        let game = JsonValue::Object(JsonObject::new().with("id", "lorcana"));
        let with_games = JsonValue::Object(JsonObject::new().with("games", JsonValue::Array(vec![game])));
        assert_eq!(describe_games_field(&with_games), "1 game(s) [lorcana]");
        assert_eq!(describe_games_field(&JsonValue::Object(JsonObject::new())), "missing");
        let not_a_list = JsonValue::Object(JsonObject::new().with("games", "oops"));
        assert_eq!(describe_games_field(&not_a_list), "not a list");
    }

    #[test]
    fn undecodable_lines_say_why() {
        assert!(describe_undecodable_line("{\"payload\":{}}").contains("no string \"type\" field"));
        let cut_off_line = "{\"type\":\"lobbyState\",\"payl";
        assert!(describe_undecodable_line(cut_off_line).starts_with(&format!("{} bytes", cut_off_line.len())));
    }

    #[test]
    fn lines_are_appended_to_the_save_folder_log() {
        let folder = std::env::temp_dir().join(format!("gametable_diagnostics_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        write_server_diagnostic(&folder, "first");
        write_server_diagnostic(&folder, "second");
        let text = std::fs::read_to_string(folder.join(SERVER_DIAGNOSTICS_LOG_FILE_NAME)).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.lines().next().unwrap().ends_with("first"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
