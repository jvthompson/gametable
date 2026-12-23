//! Times the card list's filtering and sorting on a game, the work the editor repeats while it draws:
//!
//! ```text
//! cargo run --release -p gametable --example filter_speed -- <gamedef.json>
//! ```

use std::collections::HashMap;
use std::time::Instant;

use gametable::data::game_folder::read_game;
use gametable::ui::card_filter_bar::CardFilterState;
use gametable_core::models::CardDefinition;

/// Runs `work` once (the first time, when nothing is kept yet) and then `repeats` more times (every later
/// frame), printing both.
fn time(label: &str, repeats: u32, mut work: impl FnMut() -> usize) {
    let start = Instant::now();
    let result = work();
    let first = start.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    for _ in 0..repeats {
        work();
    }
    let later = start.elapsed().as_secs_f64() * 1000.0 / f64::from(repeats);
    println!("{label:<44} first {first:>7.2} ms   again {later:>7.3} ms   ({result} cards)");
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Usage: filter_speed <gamedef.json>");
        std::process::exit(2);
    };
    let game = read_game(&path).expect("the game loads");
    println!(
        "{}: {} cards, {} sets, {} tag groups",
        game.name,
        game.cards().len(),
        game.sets.len(),
        game.tag_groups.len()
    );

    let mut state = CardFilterState::new(&game);
    time("no filter, no sort", 20, || state.visible_indices(&game).len());

    time("pointer index of every card (per frame)", 20, || {
        let index: HashMap<*const CardDefinition, usize> =
            game.cards().iter().enumerate().map(|(position, card)| (card as *const CardDefinition, position)).collect();
        index.len()
    });

    state.query = "lu".to_string();
    time("search \"lu\"", 20, || state.visible_indices(&game).len());
    state.query = "luke skywalker".to_string();
    time("search \"luke skywalker\"", 20, || state.visible_indices(&game).len());
    state.query = String::new();

    if let Some(group) = game.tag_groups.iter().find(|group| !group.tags.is_empty()) {
        state.selected.entry(group.id.clone()).or_default().insert(group.tags[0].clone());
        time(&format!("tag filter {}: {}", group.name, group.tags[0]), 20, || state.visible_indices(&game).len());
        state.clear(&game);
    }

    if let Some(set) = game.sets.first() {
        state.sets.insert(set.id.clone());
        time("one set", 20, || state.visible_indices(&game).len());
        state.clear(&game);
    }

    state.sort_key = Some("name".to_string());
    time("sorted by name", 20, || state.visible_indices(&game).len());
    state.sort_key = Some("set".to_string());
    time("sorted by set", 20, || state.visible_indices(&game).len());
    if let Some(group) = game.tag_groups.first() {
        state.sort_key = Some(group.id.clone());
        time(&format!("sorted by tag group {}", group.name), 20, || state.visible_indices(&game).len());
    }
}
