//! Drawing the dice tray: each die is turned and flattened onto the screen on the CPU and drawn
//! as filled polygons (the renderer is 2D), then the result banner.

use crate::app::Frame;
use crate::graphics::draw_list::{Color, Transform};
use crate::graphics::tessellation::DrawMode;
use crate::ui::draw::TextOptions;
use crate::ui::theme::fixed;

use super::face_art::{FACE_UNITS, FaceArt, draw_custom_face, text_detail};
use super::math::Vector3;
use super::shapes::{DieFace, DieShape};
use super::tray::{BANNER_HEIGHT, DiceThrow, DiceTray, DiePose};

const BANNER_WIDTH: f32 = 340.0;
/// The light comes from the upper left, in front of the dice.
const TOWARDS_LIGHT: Vector3 = Vector3::new(-0.45, -0.6, -0.65);

pub fn draw_dice_tray(frame: &mut Frame, tray: &DiceTray) {
    let now = tray.now();
    let (screen_width, screen_height) = frame.ui.screen_size();
    let screen_middle = (screen_width / 2.0, screen_height / 2.0);
    for throw in &tray.throws {
        let opacity = throw.opacity(now);
        if opacity <= 0.0 {
            continue;
        }
        if let Some(shape) = &throw.shape {
            let mut poses: Vec<DiePose> = throw
                .dice
                .iter()
                .map(|die| {
                    let pose = throw.pose(die, now);
                    DiePose {
                        ground_x: pose.ground_x + screen_middle.0,
                        ground_y: pose.ground_y + screen_middle.1,
                        ..pose
                    }
                })
                .collect();
            // Dice higher off the table are drawn over the ones below them.
            poses.sort_by(|a, b| a.height.total_cmp(&b.height));
            for pose in &poses {
                draw_shadow(frame, pose, throw.die_radius, opacity);
            }
            for pose in &poses {
                draw_die(frame, shape, pose, throw.die_radius, throw.die_color, opacity, FaceArt::Numbers);
            }
        }
        if throw.has_settled(now) {
            let shown_for = throw.seconds_since_throw(now) - throw.seconds_until_result();
            let appearing = (shown_for / 0.15).clamp(0.0, 1.0);
            draw_banner(frame, throw, screen_middle, opacity * appearing);
        }
    }
}

/// The soft shadow under a die, smaller the higher it is.
pub fn draw_shadow(frame: &mut Frame, pose: &DiePose, die_radius: f32, opacity: f32) {
    let shrink = 1.0 / (1.0 + pose.height / 120.0);
    let list = frame.ui.list();
    list.push();
    list.translate(pose.ground_x, pose.ground_y + die_radius * 0.55);
    list.scale(1.0, 0.35);
    list.set_color(Color::rgba(0.0, 0.0, 0.0, 0.28 * opacity * shrink));
    list.circle(DrawMode::Fill, 0.0, 0.0, die_radius * 0.95 * shrink, None);
    list.pop();
}

/// A die at `pose`, `die_radius` from its middle to its furthest corner, its faces showing `art`.
pub fn draw_die(
    frame: &mut Frame,
    shape: &DieShape,
    pose: &DiePose,
    die_radius: f32,
    die_color: Color,
    opacity: f32,
    art: FaceArt,
) {
    // A die in the air is lifted up the screen and drawn a little bigger, as if nearer.
    let scale = die_radius * (1.0 + pose.height / 500.0);
    let (center_x, center_y) = (pose.ground_x, pose.ground_y - pose.height * 0.6);
    let to_screen = |point: Vector3| (center_x + point.x * scale, center_y + point.y * scale);
    let corners: Vec<(f32, f32)> =
        shape.corners.iter().map(|&corner| to_screen(pose.rotation.rotate(corner))).collect();
    let number_color = number_color_on(die_color).with_alpha_multiplied(opacity);
    let edge_color = shaded(die_color, 0.55).with_alpha_multiplied(opacity);
    let towards_light = TOWARDS_LIGHT.normalized();
    for face in &shape.faces {
        let normal = pose.rotation.rotate(face.normal);
        // Faces turned away are hidden behind the ones in front (dice are convex).
        if normal.z >= -0.01 {
            continue;
        }
        let outline: Vec<f32> =
            face.corner_indices.iter().flat_map(|&index| [corners[index].0, corners[index].1]).collect();
        let brightness = 0.55 + 0.45 * normal.dot(towards_light).max(0.0);
        let list = frame.ui.list();
        list.set_color(shaded(die_color, brightness).with_alpha_multiplied(opacity));
        list.polygon(DrawMode::Fill, &outline);
        list.set_color(edge_color);
        list.set_line_width(1.0);
        list.polygon(DrawMode::Line, &outline);
        // What is on faces seen nearly edge-on fades out rather than squash into a smear.
        let legibility = ((-normal.z - 0.2) / 0.3).clamp(0.0, 1.0);
        if legibility > 0.0 {
            let placement = FacePlacement { pose, scale, die_center: (center_x, center_y) };
            draw_face_contents(frame, shape, face, &placement, number_color, legibility, art);
        }
    }
}

/// Where a die is drawn on screen.
struct FacePlacement<'a> {
    pose: &'a DiePose,
    /// Screen pixels per unit of the die's shape.
    scale: f32,
    die_center: (f32, f32),
}

/// What is printed on a face, mapped onto it so it tilts and turns with it.
fn draw_face_contents(
    frame: &mut Frame,
    shape: &DieShape,
    face: &DieFace,
    placement: &FacePlacement,
    color: Color,
    legibility: f32,
    art: FaceArt,
) {
    let FacePlacement { pose, scale, die_center } = *placement;
    let right = pose.rotation.rotate(face.text_up.cross(face.normal));
    let down = pose.rotation.rotate(-face.text_up);
    let center = pose.rotation.rotate(face.center);
    let units_per_face_unit = face.text_height / FACE_UNITS * scale;
    let onto_face = Transform {
        a: right.x * units_per_face_unit,
        b: right.y * units_per_face_unit,
        c: down.x * units_per_face_unit,
        d: down.y * units_per_face_unit,
        tx: die_center.0 + center.x * scale,
        ty: die_center.1 + center.y * scale,
    };
    frame.ui.list().push();
    frame.ui.list().apply_transform(&onto_face);
    match art {
        FaceArt::Numbers => {
            // Laid out `detail` times bigger and shrunk back, so large numbers stay sharp.
            let detail = text_detail(frame);
            frame.ui.list().scale(1.0 / detail, 1.0 / detail);
            let (box_width, box_height) = (FACE_UNITS * 3.0 * detail, FACE_UNITS * 1.3 * detail);
            let options = TextOptions::new()
                .size(FACE_UNITS * detail)
                .bold()
                .color(color.with_alpha_multiplied(legibility))
                .width(box_width)
                .centered()
                .middle_of(box_height);
            frame.text(&face.label(shape.sides), -box_width / 2.0, -box_height / 2.0, options);
        }
        FaceArt::Custom(custom) => draw_custom_face(frame, custom, face.number, color, legibility),
    }
    frame.ui.list().pop();
}

/// The roller's name, the total large, and what was rolled.
fn draw_banner(frame: &mut Frame, throw: &DiceThrow, screen_middle: (f32, f32), opacity: f32) {
    let (center_x, center_y) = (screen_middle.0 + throw.banner_center.0, screen_middle.1 + throw.banner_center.1);
    let (x, y) = (center_x - BANNER_WIDTH / 2.0, center_y - BANNER_HEIGHT / 2.0);
    frame.fill_rect(x, y, BANNER_WIDTH, BANNER_HEIGHT, 16.0, fixed::OVERLAY_PANEL.with_alpha_multiplied(opacity));
    let white = Color::rgba(1.0, 1.0, 1.0, opacity);
    let faint = Color::rgba(1.0, 1.0, 1.0, 0.6 * opacity);
    let name_options =
        TextOptions::new().size(20.0).medium().color(white).width(BANNER_WIDTH - 32.0).centered().ellipsis();
    frame.text(&throw.roller_name, x + 16.0, y + 14.0, name_options);
    let total_options = TextOptions::new().size(64.0).bold().color(white).width(BANNER_WIDTH).centered();
    frame.text(&throw.roll.total().to_string(), x, y + 40.0, total_options);
    let label_options = TextOptions::new().size(16.0).color(faint).width(BANNER_WIDTH).centered();
    frame.text(&throw.roll.dice_label(), x, y + BANNER_HEIGHT - 32.0, label_options);
}

fn shaded(color: Color, brightness: f32) -> Color {
    Color::rgba(
        (color.red * brightness).min(1.0),
        (color.green * brightness).min(1.0),
        (color.blue * brightness).min(1.0),
        color.alpha,
    )
}

/// How far apart a number's colour and its die's colour must be (the WCAG contrast ratio for
/// normal text).
const MINIMUM_NUMBER_CONTRAST: f32 = 4.5;

/// The die's inverse colour (blue numbers on orange dice), taken lighter or darker until it stands
/// out clearly against the die. Mid-grey dice, whose inverse is also mid-grey, end up with white
/// or black numbers.
pub fn number_color_on(die_color: Color) -> Color {
    let inverse = Color::rgba(1.0 - die_color.red, 1.0 - die_color.green, 1.0 - die_color.blue, 1.0);
    let die_luminance = relative_luminance(die_color);
    let towards = if die_luminance > 0.18 { Color::rgba(0.0, 0.0, 0.0, 1.0) } else { Color::rgba(1.0, 1.0, 1.0, 1.0) };
    for step in 0..=20 {
        let candidate = mix(inverse, towards, step as f32 / 20.0);
        if contrast_ratio(relative_luminance(candidate), die_luminance) >= MINIMUM_NUMBER_CONTRAST {
            return candidate;
        }
    }
    towards
}

fn mix(from: Color, to: Color, fraction: f32) -> Color {
    let blend = |a: f32, b: f32| a + (b - a) * fraction;
    Color::rgba(blend(from.red, to.red), blend(from.green, to.green), blend(from.blue, to.blue), 1.0)
}

/// sRGB relative luminance (WCAG).
fn relative_luminance(color: Color) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(color.red) + 0.7152 * linear(color.green) + 0.0722 * linear(color.blue)
}

fn contrast_ratio(first_luminance: f32, second_luminance: f32) -> f32 {
    let (lighter, darker) = (first_luminance.max(second_luminance), first_luminance.min(second_luminance));
    (lighter + 0.05) / (darker + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_take_the_inverse_colour_and_always_stand_out() {
        let orange = Color::rgba(1.0, 0.6, 0.0, 1.0);
        let on_orange = number_color_on(orange);
        assert!(on_orange.blue > on_orange.red, "blue-ish numbers on an orange die: {on_orange:?}");
        let colors = [
            orange,
            Color::rgba(0.5, 0.5, 0.5, 1.0),
            Color::rgba(0.95, 0.93, 0.86, 1.0),
            Color::rgba(0.1, 0.1, 0.4, 1.0),
            Color::rgba(0.0, 0.8, 0.3, 1.0),
            Color::rgba(0.9, 0.1, 0.1, 1.0),
            Color::rgba(1.0, 1.0, 0.0, 1.0),
        ];
        for die_color in colors {
            let number = number_color_on(die_color);
            let contrast = contrast_ratio(relative_luminance(number), relative_luminance(die_color));
            assert!(contrast >= MINIMUM_NUMBER_CONTRAST, "{die_color:?} -> {number:?} ({contrast})");
        }
    }
}
