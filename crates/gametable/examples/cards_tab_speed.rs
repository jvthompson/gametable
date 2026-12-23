//! Times the Game Definition Editor's Cards tab, drawn frame after frame without a GPU:
//!
//! ```text
//! cargo run --release -p gametable --example cards_tab_speed -- <gamedef.json>
//! ```

use std::time::Instant;

use gametable::app::harness::UiHarness;
use gametable::data::game_folder::read_game;
use gametable::screens::gamedef::EditorModel;
use gametable::screens::gamedef::card_view_tab::CardViewTab;
use gametable::screens::gamedef::common::StableKeys;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Usage: cards_tab_speed <gamedef.json>");
        std::process::exit(2);
    };
    let game = read_game(&path).expect("the game loads");
    let folder = std::path::Path::new(&path).parent().unwrap().to_string_lossy().into_owned();
    let mut card_keys = StableKeys::default();
    card_keys.sync(game.cards().len());
    println!("{}: {} cards", game.name, game.cards().len());
    let mut model = EditorModel { folder_path: folder, game, card_keys };
    let mut tab = CardViewTab::new(&model.game);
    tab.select_first(&model);
    let mut harness = UiHarness::new();

    let mut times = Vec::new();
    for _ in 0..40 {
        let start = Instant::now();
        harness.frame(|frame| tab.draw(frame, &mut model, 0.0, 40.0, 1280.0, 680.0));
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let first = times[0];
    let mut later = times[5..].to_vec();
    later.sort_by(f64::total_cmp);
    println!(
        "first frame {first:.1} ms; later frames: median {:.1} ms, slowest {:.1} ms",
        later[later.len() / 2],
        later[later.len() - 1]
    );
}
