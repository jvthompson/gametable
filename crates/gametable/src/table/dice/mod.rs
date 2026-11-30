//! 3D dice for `/roll` (a GameTable addition): every player sees dice tumble across the table and
//! land on the rolled results, then a banner with the roller's name and the total.
//!
//! - `face_art`: what faces show: numbers, or a custom die's glyph entries.
//! - `math`: vectors and rotations.
//! - `shapes`: the d4, d6, d8, d10, d12 and d20 and the numbers on their faces.
//! - `tray`: the throws over time, and where each die is.
//! - `render`: drawing the dice and the banner.

pub mod face_art;
pub mod math;
pub mod render;
pub mod shapes;
pub mod tray;

pub use render::draw_dice_tray;
pub use tray::DiceTray;
