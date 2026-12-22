//! Measures what a game definition costs in memory and time, so the game-format rework can show its
//! gain stage by stage. Read only: it loads game folders and never writes.
//!
//! ```text
//! cargo run --release -p gametable --example gamedef_memory -- D:/CardfluxLibrary/game_library
//! cargo run --release -p gametable --example gamedef_memory -- <library folder> ahlcg swu
//! ```
//!
//! Per game it prints the heap held by the loaded definition, what one clone of it costs (the editor
//! clones the whole game in many places), how long an equality check takes (the undo history compares
//! the game with its last snapshot), and what one undo step costs. Only the standard library is used:
//! a counting allocator wraps the system one.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use gametable::data::game_loader::load_from_folder;
use gametable::screens::gamedef::history::UndoHistory;
use gametable_core::models::GameDefinition;

/// The system allocator that keeps count of the bytes currently allocated.
struct CountingAllocator;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(pointer, layout, new_size) };
        if !moved.is_null() {
            LIVE_BYTES.fetch_add(new_size, Ordering::Relaxed);
            LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn live_bytes() -> usize {
    LIVE_BYTES.load(Ordering::Relaxed)
}

fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// One measured game.
struct Measurement {
    name: String,
    cards: usize,
    file_kilobytes: u64,
    heap_bytes: usize,
    load_milliseconds: f64,
    clone_bytes: usize,
    clone_milliseconds: f64,
    equality_milliseconds: f64,
    step_bytes: usize,
    step_milliseconds: f64,
}

fn measure(folder: &str, name: &str) -> Option<Measurement> {
    let file_kilobytes = std::fs::metadata(format!("{folder}/gamedef.json")).map_or(0, |meta| meta.len() / 1024);
    let before = live_bytes();
    let started = Instant::now();
    let (mut games, _) = load_from_folder(folder);
    let load_milliseconds = started.elapsed().as_secs_f64() * 1000.0;
    let mut game: GameDefinition = games.pop()?;
    drop(games);
    let heap_bytes = live_bytes().saturating_sub(before);

    // One clone of the whole game, and the equality check the undo history does against its snapshot.
    let before = live_bytes();
    let started = Instant::now();
    let copy = game.clone();
    let clone_milliseconds = started.elapsed().as_secs_f64() * 1000.0;
    let clone_bytes = live_bytes().saturating_sub(before);
    let started = Instant::now();
    let same = copy == game;
    let equality_milliseconds = started.elapsed().as_secs_f64() * 1000.0;
    assert!(same, "a clone equals its original");
    drop(copy);

    // Ten undo steps, each after editing one card's title: the average cost of a step.
    let mut history = UndoHistory::new(game.clone());
    let before = live_bytes();
    let started = Instant::now();
    const STEPS: usize = 10;
    let card_count = game.cards().len().max(1);
    for step in 0..STEPS {
        if let Some(card) = game.cards_mut().get_mut(step % card_count) {
            card.card_title.push('x');
        }
        history.commit(&game, "Edit title");
    }
    let step_milliseconds = started.elapsed().as_secs_f64() * 1000.0 / STEPS as f64;
    let step_bytes = live_bytes().saturating_sub(before) / STEPS;

    Some(Measurement {
        name: name.to_string(),
        cards: game.cards().len(),
        file_kilobytes,
        heap_bytes,
        load_milliseconds,
        clone_bytes,
        clone_milliseconds,
        equality_milliseconds,
        step_bytes,
        step_milliseconds,
    })
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let library = arguments.next().unwrap_or_else(|| "D:/CardfluxLibrary/game_library".to_string());
    let wanted: Vec<String> = arguments.collect();
    let mut folders: Vec<(String, String)> = std::fs::read_dir(&library)
        .expect("the library folder can be read")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("gamedef.json").is_file())
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path().to_string_lossy().into_owned()))
        .filter(|(name, _)| wanted.is_empty() || wanted.contains(name))
        .collect();
    folders.sort();

    println!("size of one CardDefinition: {} bytes", std::mem::size_of::<gametable_core::models::CardDefinition>());
    println!(
        "| game | cards | file KB | heap MB | bytes/card | load ms | clone MB | clone ms | == ms | step KB | step ms |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for (name, folder) in folders {
        let Some(m) = measure(&folder, &name) else {
            println!("| {name} | (could not load) |");
            continue;
        };
        let per_card = m.heap_bytes.checked_div(m.cards).unwrap_or(0);
        println!(
            "| {} | {} | {} | {:.1} | {} | {:.0} | {:.1} | {:.1} | {:.1} | {:.0} | {:.1} |",
            m.name,
            m.cards,
            m.file_kilobytes,
            megabytes(m.heap_bytes),
            per_card,
            m.load_milliseconds,
            megabytes(m.clone_bytes),
            m.clone_milliseconds,
            m.equality_milliseconds,
            m.step_bytes as f64 / 1024.0,
            m.step_milliseconds,
        );
    }
}
