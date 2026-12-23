//! Prints what the Problems page finds in each game of a library (reads only):
//!
//! ```text
//! cargo run -p gametable --example problems_report -- <library folder>
//! ```

use gametable::data::game_folder::read_game;
use gametable::screens::gamedef::problems::find_problems;

fn main() {
    let Some(library) = std::env::args().nth(1) else {
        eprintln!("Usage: problems_report <library folder>");
        std::process::exit(2);
    };
    let mut folders: Vec<_> = std::fs::read_dir(&library).unwrap().flatten().filter(|entry| entry.path().is_dir()).collect();
    folders.sort_by_key(|entry| entry.file_name());
    for entry in folders {
        let manifest = entry.path().join("gamedef.json");
        if !manifest.is_file() {
            continue;
        }
        let Ok(game) = read_game(&manifest.to_string_lossy()) else { continue };
        let problems = find_problems(&game);
        println!("{} ({} cards): {} problems", game.name, game.cards().len(), problems.len());
        for problem in problems {
            println!("   [{:?}] {:?}: {}", problem.severity, problem.page, problem.message);
        }
    }
}
