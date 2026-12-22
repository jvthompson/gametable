//! The importer's engine: turns JSON in other shapes into GameTable cards. Pure data in, data out (no files,
//! no network), so it is easy to test; the editor's wizard and the image downloader sit on top of it.
//!
//! 1. [`scan`] finds the list of cards in a source file and summarises every field.
//! 2. [`mapping`] says which source value goes where on a card, and can be saved as a profile.
//! 3. [`build`] applies a mapping to the records.
//! 4. [`merge`] plans (a dry run) and applies the result to a game that may already have cards.
//! 5. [`presets`] proposes mappings: built-in ones for known sources and a guesser for the rest.

pub mod build;
pub mod mapping;
pub mod merge;
pub mod presets;
pub mod scan;

pub use build::*;
pub use mapping::*;
pub use merge::*;
pub use presets::*;
pub use scan::*;
