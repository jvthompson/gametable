//! Converts a game folder to the current file layout (format 2) in place, keeping the old
//! `gamedef.json` as `gamedef.v1.json.bak`:
//!
//! ```text
//! cargo run -p gametable --example gamedef_convert -- <game folder>
//! ```

use gametable::data::game_folder::{read_game, write_game};

fn main() {
    let Some(folder) = std::env::args().nth(1) else {
        eprintln!("Usage: gamedef_convert <game folder>");
        std::process::exit(2);
    };
    let manifest_path = format!("{folder}/gamedef.json");
    let game = match read_game(&manifest_path) {
        Ok(game) => game,
        Err(error) => {
            eprintln!("Could not read {manifest_path}: {error}");
            std::process::exit(1);
        }
    };
    match write_game(&folder, &game) {
        Ok(report) => println!(
            "{}: {} cards; wrote {} files, left {} as they were, removed {}{}",
            game.id,
            game.cards().len(),
            report.files_written,
            report.files_unchanged,
            report.files_removed,
            if report.converted_from_format_1 { " (converted from format 1)" } else { "" }
        ),
        Err(error) => {
            eprintln!("Could not save: {error}");
            std::process::exit(1);
        }
    }
}
