//! What is printed on a die's faces: plain numbers (the `/roll` dice) or a custom die's glyph
//! entries, each an amount followed by a glyph image, stacked one above the other, with any cost
//! drawn small in the face's bottom-right corner.

use std::collections::HashMap;
use std::path::Path;

use gametable_core::models::{CustomDie, CustomGlyph, DieFaceContent, FaceEntry};

use crate::app::Frame;
use crate::data::file_system::join_path;
use crate::graphics::draw_list::{Color, TextureInfo};
use crate::graphics::image_cache::ImageStatus;
use crate::graphics::image_data::RgbaImage;
use crate::ui::draw::TextOptions;
use crate::ui::theme::Weight;

/// The folder under a game that holds glyph images.
pub const GLYPHS_FOLDER: &str = "_glyphs";
/// Glyph silhouettes are made no bigger than this, in pixels.
const SILHOUETTE_MAXIMUM_SIZE: u32 = 256;

/// One glyph as drawn: its image file (if any) and whether it takes the die's number colour.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphArt {
    pub glyph_id: String,
    pub image_path: Option<String>,
    pub colorable: bool,
}

/// Everything needed to draw a custom die's faces.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomDieArt {
    /// Face 1 first.
    pub faces: Vec<DieFaceContent>,
    pub glyphs: HashMap<String, GlyphArt>,
}

impl CustomDieArt {
    /// `None` when the die's faces can't be read (the editor shows why).
    pub fn new(die: &CustomDie, glyphs: &[CustomGlyph], game_folder: Option<&str>) -> Option<CustomDieArt> {
        let faces = die.faces(glyphs).ok()?;
        let glyphs = glyphs
            .iter()
            .map(|glyph| {
                let image_path = match (game_folder, glyph.image_path.as_deref()) {
                    (Some(folder), Some(file)) => Some(join_path(&[folder, GLYPHS_FOLDER, file])),
                    _ => None,
                };
                let art = GlyphArt { glyph_id: glyph.glyph_id.clone(), image_path, colorable: glyph.colorable };
                (glyph.glyph_id.clone(), art)
            })
            .collect();
        Some(CustomDieArt { faces, glyphs })
    }
}

/// What a die's faces show.
#[derive(Debug, Clone, Copy)]
pub enum FaceArt<'a> {
    /// The face's number, as on `/roll` dice.
    Numbers,
    Custom(&'a CustomDieArt),
}

/// How a face's contents are placed: `onto_face` maps a box of `FACE_UNITS` x `FACE_UNITS`
/// centred on the origin onto the middle of the face.
pub const FACE_UNITS: f32 = 32.0;
/// The size the face's contents may fill, in face units (a square inside the face's circle).
const CONTENT_BOX: f32 = 38.0;
const LINE_HEIGHT: f32 = 32.0;
const GAP_BEFORE_GLYPH: f32 = 3.0;

/// Of the content box, how much a face's entries get when the face also has a cost, and how
/// far up and left of the middle they move to make room for it.
const ENTRIES_SHARE_WITH_COST: f32 = 0.72;
const ENTRIES_OFFSET_WITH_COST: f32 = -0.12;
/// Of the content box, how big the cost badge is, and where its middle sits (right and down).
const COST_SHARE: f32 = 0.36;
const COST_OFFSET: f32 = 0.32;

/// Draws a custom face's entries centred at the origin of the current transform, in face units,
/// with its cost (if any) small in the bottom-right corner.
pub fn draw_custom_face(frame: &mut Frame, art: &CustomDieArt, face_number: u32, number_color: Color, opacity: f32) {
    let Some(face) = art.faces.get(face_number as usize - 1) else { return };
    if face.is_blank() {
        return;
    }
    if face.costs.is_empty() {
        draw_entry_lines(frame, art, &face.entries, 0.0, CONTENT_BOX, number_color, opacity);
        return;
    }
    draw_entry_lines(
        frame,
        art,
        &face.entries,
        CONTENT_BOX * ENTRIES_OFFSET_WITH_COST,
        CONTENT_BOX * ENTRIES_SHARE_WITH_COST,
        number_color,
        opacity,
    );
    draw_entry_lines(
        frame,
        art,
        &face.costs,
        CONTENT_BOX * COST_OFFSET,
        CONTENT_BOX * COST_SHARE,
        number_color,
        opacity,
    );
}

/// Entries stacked one per line and shrunk to fit a `box_size` square whose middle is
/// `box_offset` right of and below the origin (face units).
fn draw_entry_lines(
    frame: &mut Frame,
    art: &CustomDieArt,
    entries: &[FaceEntry],
    box_offset: f32,
    box_size: f32,
    number_color: Color,
    opacity: f32,
) {
    if entries.is_empty() {
        return;
    }
    // Laid out `detail` times bigger and shrunk back, so text drawn large stays sharp.
    let detail = text_detail(frame);
    let (line_height, gap_before_glyph, content_box) =
        (LINE_HEIGHT * detail, GAP_BEFORE_GLYPH * detail, box_size * detail);
    // Lay every line out at full size, then shrink the lot to fit the box.
    let lines: Vec<(String, f32)> = entries
        .iter()
        .map(|entry| {
            let label = entry.amount_label();
            let label_width = if label.is_empty() { 0.0 } else { frame.text_width(&label, line_height, Weight::Bold) };
            (label, label_width)
        })
        .collect();
    let line_widths: Vec<f32> = lines
        .iter()
        .map(
            |(label, label_width)| {
                if label.is_empty() { line_height } else { label_width + gap_before_glyph + line_height }
            },
        )
        .collect();
    let widest = line_widths.iter().copied().fold(0.0, f32::max);
    let total_height = line_height * lines.len() as f32;
    let fit = (content_box / widest).min(content_box / total_height).min(1.0);
    let list = frame.ui.list();
    list.push();
    list.translate(box_offset, box_offset);
    list.scale(fit / detail, fit / detail);
    let mut line_y = -total_height / 2.0;
    for ((entry, (label, label_width)), line_width) in entries.iter().zip(&lines).zip(&line_widths) {
        let mut x = -line_width / 2.0;
        if !label.is_empty() {
            let options =
                TextOptions::new().size(line_height).bold().color(number_color.with_alpha_multiplied(opacity));
            frame.text(label, x, line_y - line_height * 0.12, options);
            x += label_width + gap_before_glyph;
        }
        if let Some(glyph) = art.glyphs.get(&entry.glyph_id) {
            draw_glyph(frame, glyph, x, line_y, line_height, number_color, opacity);
        }
        line_y += line_height;
    }
    frame.ui.list().pop();
}

/// How much bigger than its face units to lay text out so it is drawn near its real size on
/// screen: 1, 2, 4 or 8 (powers of two, so only a few font sizes are ever made).
pub fn text_detail(frame: &mut Frame) -> f32 {
    let transform = frame.ui.list().transform();
    let pixels_per_unit = (transform.a * transform.d - transform.b * transform.c).abs().sqrt();
    let mut detail = 1.0;
    while detail < 8.0 && detail * 1.5 < pixels_per_unit {
        detail *= 2.0;
    }
    detail
}

/// A glyph's image fitted into a `size` square at `x, y`; its id as text when it has no image.
fn draw_glyph(frame: &mut Frame, glyph: &GlyphArt, x: f32, y: f32, size: f32, number_color: Color, opacity: f32) {
    let texture = glyph.image_path.as_deref().and_then(|path| glyph_texture(frame, path, glyph.colorable));
    let Some(texture) = texture else {
        let options = TextOptions::new()
            .size(size * 0.8)
            .bold()
            .width(size * 2.0)
            .centered()
            .middle_of(size)
            .color(number_color.with_alpha_multiplied(opacity));
        frame.text(&glyph.glyph_id, x - size / 2.0, y, options);
        return;
    };
    let scale = size / texture.width.max(texture.height).max(1.0);
    let (drawn_width, drawn_height) = (texture.width * scale, texture.height * scale);
    let tint = if glyph.colorable { number_color } else { Color::WHITE };
    let list = frame.ui.list();
    list.set_color(tint.with_alpha_multiplied(opacity));
    list.draw_texture(
        texture,
        None,
        x + (size - drawn_width) / 2.0,
        y + (size - drawn_height) / 2.0,
        0.0,
        scale,
        scale,
        0.0,
        0.0,
    );
}

/// The glyph's texture: as it is, or for a colorable glyph a white silhouette (every visible
/// pixel white, its transparency kept) to tint with the number colour. `None` while loading.
fn glyph_texture(frame: &mut Frame, path: &str, colorable: bool) -> Option<TextureInfo> {
    if !colorable {
        return frame.images.get(path);
    }
    let key = format!("glyph-silhouette:{path}");
    if frame.images.status(&key).is_none() {
        match RgbaImage::load(Path::new(path)) {
            Ok(image) => frame.images.put_rgba(&key, silhouette(image.downscaled_to_fit(SILHOUETTE_MAXIMUM_SIZE))),
            // An empty image records the failure, so the file isn't read again every frame.
            Err(_) => {
                let _ = frame.images.put_bytes(&key, &[]);
            }
        }
    }
    match frame.images.status(&key) {
        Some(ImageStatus::Ready) => frame.images.uploaded(&key),
        _ => None,
    }
}

/// Every pixel white, keeping its transparency.
pub fn silhouette(mut image: RgbaImage) -> RgbaImage {
    for pixel in image.pixels.as_chunks_mut::<4>().0 {
        pixel[0] = 255;
        pixel[1] = 255;
        pixel[2] = 255;
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silhouette_keeps_only_the_shape() {
        let image = RgbaImage { width: 2, height: 1, pixels: vec![10, 20, 30, 255, 40, 50, 60, 0] };
        assert_eq!(silhouette(image).pixels, vec![255, 255, 255, 255, 255, 255, 255, 0]);
    }

    #[test]
    fn art_comes_only_from_readable_faces() {
        let glyphs = vec![CustomGlyph {
            glyph_id: "S".into(),
            name: "Sword".into(),
            image_path: Some("sword.png".into()),
            colorable: true,
        }];
        let mut die = CustomDie {
            id: "d".into(),
            name: "D".into(),
            sides: 4,
            faces_text: "1S, 2S, 0, S".into(),
            ..CustomDie::default()
        };
        let art = CustomDieArt::new(&die, &glyphs, Some("game")).expect("art");
        assert_eq!(art.faces.len(), 4);
        assert_eq!(
            art.glyphs["S"].image_path.as_deref(),
            Some(join_path(&["game", GLYPHS_FOLDER, "sword.png"]).as_str())
        );
        die.faces_text = "1S, 2S".into();
        assert!(CustomDieArt::new(&die, &glyphs, Some("game")).is_none());
    }
}
