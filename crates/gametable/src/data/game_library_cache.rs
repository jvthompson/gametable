//! The game library, loaded once on a background thread and shared by every game picker.
//! GameTable addition: the original reloaded every game on the UI thread each time a picker
//! opened, which froze the window for a moment with a large library.
//!
//! A loaded library is reused for as long as its game files look unchanged: the same game
//! folders and packages, with each `gamedef.json` and package keeping its size and modified time.
//! Editor saves, extracted or installed packages and games copied in from outside are therefore
//! picked up the next time a picker asks, without any of them having to report the change.

use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use gametable_core::game_archive::is_game_package_path;
use gametable_core::models::GameDefinition;

use super::file_system::{join_path, list_folder};
use super::game_loader::{GameLoadError, load_games_from_folder};

/// Every game in one library folder.
#[derive(Debug)]
pub struct LoadedGameLibrary {
    pub folder_path: String,
    /// Sorted by name.
    pub games: Vec<GameDefinition>,
    pub errors: Vec<GameLoadError>,
}

impl LoadedGameLibrary {
    pub fn game_by_id(&self, game_id: &str) -> Option<&GameDefinition> {
        self.games.iter().find(|game| game.id == game_id)
    }
}

/// The size and modified time of one game's definition file (`gamedef.json`, or the package).
#[derive(Debug, Clone, PartialEq)]
struct GameFileStamp {
    entry_name: String,
    size: u64,
    modified_at: f64,
}

/// What the library's game files looked like when it was loaded.
type LibraryStamp = Vec<GameFileStamp>;

/// The stamp of every game folder's `gamedef.json` (name compared ignoring case, as the loader
/// does) and every `.gamedef` package directly in the library folder.
fn read_library_stamp(folder_path: &str) -> LibraryStamp {
    let mut stamps = Vec::new();
    for entry in list_folder(Path::new(folder_path)).unwrap_or_default() {
        if entry.name.starts_with('.') {
            continue;
        }
        if entry.is_folder {
            let game_folder = join_path(&[folder_path, &entry.name]);
            for file in list_folder(Path::new(&game_folder)).unwrap_or_default() {
                if !file.is_folder && file.name.eq_ignore_ascii_case("gamedef.json") {
                    stamps.push(GameFileStamp {
                        entry_name: format!("{}/{}", entry.name, file.name),
                        size: file.size,
                        modified_at: file.modified_at,
                    });
                }
            }
        } else if is_game_package_path(&entry.name) {
            stamps.push(GameFileStamp { entry_name: entry.name, size: entry.size, modified_at: entry.modified_at });
        }
    }
    stamps
}

/// The newest library load, finished or still running.
struct LibraryLoad {
    /// Tells a finished background load whether it is still the one wanted.
    load_number: u64,
    folder_path: String,
    stamp: LibraryStamp,
    /// `None` while the background thread is still loading.
    library: Option<Arc<LoadedGameLibrary>>,
}

#[derive(Default)]
struct CacheState {
    loads_started: u64,
    current_load: Option<LibraryLoad>,
}

static CACHE: LazyLock<Mutex<CacheState>> = LazyLock::new(|| Mutex::new(CacheState::default()));

fn lock_cache() -> MutexGuard<'static, CacheState> {
    CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn load_and_sort(folder_path: &str) -> LoadedGameLibrary {
    let (mut games, errors) = load_games_from_folder(folder_path);
    games.sort_by(|first, second| first.name.cmp(&second.name));
    LoadedGameLibrary { folder_path: folder_path.to_string(), games, errors }
}

/// Whether the current load (finished or not) is for this folder with these files.
fn current_load_matches(state: &CacheState, folder_path: &str, stamp: &LibraryStamp) -> bool {
    state.current_load.as_ref().is_some_and(|load| load.folder_path == folder_path && &load.stamp == stamp)
}

fn start_background_load(state: &mut CacheState, folder_path: &str, stamp: LibraryStamp) {
    state.loads_started += 1;
    let load_number = state.loads_started;
    state.current_load = Some(LibraryLoad { load_number, folder_path: folder_path.to_string(), stamp, library: None });
    let folder_for_thread = folder_path.to_string();
    let spawned = std::thread::Builder::new().name("game library loader".to_string()).spawn(move || {
        let library = Arc::new(load_and_sort(&folder_for_thread));
        let mut state = lock_cache();
        if let Some(load) = state.current_load.as_mut()
            && load.load_number == load_number
        {
            load.library = Some(library);
        }
    });
    if spawned.is_err()
        && let Some(load) = state.current_load.as_mut()
    {
        // No thread to load on: load here instead, as the original did.
        load.library = Some(Arc::new(load_and_sort(folder_path)));
    }
}

/// Records a library loaded on this thread as the current one (any background load still
/// running is then ignored when it finishes).
fn store_loaded_library(state: &mut CacheState, stamp: LibraryStamp, library: Arc<LoadedGameLibrary>) {
    state.loads_started += 1;
    state.current_load = Some(LibraryLoad {
        load_number: state.loads_started,
        folder_path: library.folder_path.clone(),
        stamp,
        library: Some(library),
    });
}

/// The library in `folder_path` when it is loaded and its files are unchanged. Otherwise starts
/// loading it in the background (unless that load is already running) and returns `None`; ask
/// again on a later frame.
pub fn request_game_library(folder_path: &str) -> Option<Arc<LoadedGameLibrary>> {
    let stamp = read_library_stamp(folder_path);
    let mut state = lock_cache();
    if current_load_matches(&state, folder_path, &stamp) {
        return state.current_load.as_ref().and_then(|load| load.library.clone());
    }
    start_background_load(&mut state, folder_path, stamp);
    None
}

/// Starts loading the library in the background so it's ready when a picker first opens.
pub fn preload_game_library(folder_path: &str) {
    let _ = request_game_library(folder_path);
}

/// Like [`request_game_library`], but loads right away on this thread when the library is not
/// ready, for callers that can't wait for a later frame.
pub fn game_library_now(folder_path: &str) -> Arc<LoadedGameLibrary> {
    let stamp = read_library_stamp(folder_path);
    {
        let state = lock_cache();
        if current_load_matches(&state, folder_path, &stamp)
            && let Some(library) = state.current_load.as_ref().and_then(|load| load.library.clone())
        {
            return library;
        }
    }
    let library = Arc::new(load_and_sort(folder_path));
    store_loaded_library(&mut lock_cache(), stamp, library.clone());
    library
}

/// Forgets the loaded library so the next request loads it again (the picker's Refresh button,
/// for changes the file stamps can't see).
pub fn forget_game_library() {
    lock_cache().current_load = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits for the background load to finish.
    fn wait_for_library(folder_path: &str) -> Arc<LoadedGameLibrary> {
        for _ in 0..500 {
            if let Some(library) = request_game_library(folder_path) {
                return library;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the library never finished loading");
    }

    fn write_game(folder: &Path, id: &str, name: &str) {
        std::fs::create_dir_all(folder).unwrap();
        let text = format!(r#"{{"id":"{id}","name":"{name}","cards":[]}}"#);
        std::fs::write(folder.join("gamedef.json"), text).unwrap();
    }

    // One test, since the cache is shared by the whole process.
    #[test]
    fn loads_in_the_background_and_reloads_when_files_change() {
        let root =
            std::env::temp_dir().join(format!("gametable-library-cache-{}", gametable_core::uuid::new_v4_uuid()));
        write_game(&root.join("b"), "b", "Bravo");
        write_game(&root.join("a"), "a", "Alpha");
        let root_text = root.to_string_lossy().into_owned();

        let first = wait_for_library(&root_text);
        assert_eq!(first.games.iter().map(|game| game.name.as_str()).collect::<Vec<_>>(), ["Alpha", "Bravo"]);
        let again = request_game_library(&root_text).expect("unchanged files reuse the loaded library");
        assert!(Arc::ptr_eq(&first, &again));

        write_game(&root.join("c"), "c", "Charlie");
        assert!(request_game_library(&root_text).is_none(), "a new game folder starts a reload");
        assert_eq!(wait_for_library(&root_text).games.len(), 3);

        // A changed size is noticed even if the modified time doesn't move.
        std::fs::write(root.join("a").join("gamedef.json"), r#"{"id":"a","name":"Alpha Two","cards":[]}"#).unwrap();
        assert_eq!(wait_for_library(&root_text).game_by_id("a").unwrap().name, "Alpha Two");

        forget_game_library();
        let now = game_library_now(&root_text);
        assert_eq!(now.games.len(), 3);
        assert!(Arc::ptr_eq(&now, &request_game_library(&root_text).unwrap()));
        std::fs::remove_dir_all(root).unwrap();
    }
}
