//! The coin `/flip` tosses (a GameTable addition): every player sees a coin jump up off the table
//! in the middle of the screen, turn over at least six times, and land heads or tails up; then a
//! banner under it names the flipper and the side, as the dice banner does for `/roll`.
//!
//! Heads shows the flipper's profile picture (or a star when they have none); tails shows an X in
//! the same style as the star. Every client gets the same side (from the chat line) but picks its
//! own number of turns.
//!
//! Positions are measured from the middle of the screen, so the coin stays centred if the window
//! changes size mid-toss.

use std::f32::consts::{PI, TAU};

use gametable_core::coin::{CoinSide, SECONDS_UNTIL_COIN_LANDS};
use gametable_core::util::RandomIndexSource;

use crate::app::Frame;
use crate::graphics::draw_list::{Color, StencilCompare};
use crate::graphics::tessellation::DrawMode;
use crate::ui::draw::TextOptions;
use crate::ui::theme::fixed;

/// From leaving the table until it lands back on it.
pub const FLIGHT_SECONDS: f32 = 1.8;
/// From the toss until the banner shows (when the flip also goes into the game log).
pub const SECONDS_UNTIL_RESULT: f32 = SECONDS_UNTIL_COIN_LANDS;
/// The little bounce and wobble after it lands.
pub const LANDING_SECONDS: f32 = SECONDS_UNTIL_RESULT - FLIGHT_SECONDS;
/// How long the coin and banner stay once the coin has settled.
pub const RESULT_SECONDS: f32 = 3.0;
pub const FADE_SECONDS: f32 = 0.3;
/// The most one frame moves the coin on (a slow frame slows the toss rather than skipping it).
const MAXIMUM_SECONDS_PER_FRAME: f32 = 1.0 / 30.0;

/// Whole turns the coin makes in the air (the fewest and the most).
pub const FEWEST_REVOLUTIONS: usize = 6;
pub const MOST_REVOLUTIONS: usize = 8;
/// How high the coin goes, in screen points.
const FLIGHT_HEIGHT: f32 = 240.0;
/// How high it bounces after landing.
const BOUNCE_HEIGHT: f32 = 14.0;
/// How far it rocks (radians) as it settles.
const WOBBLE_ANGLE: f32 = 0.32;

/// The coin's size and thickness on screen when resting on the table.
pub const COIN_RADIUS: f32 = 72.0;
const COIN_THICKNESS: f32 = 10.0;
/// The banner under the coin.
const BANNER_WIDTH: f32 = 340.0;
const BANNER_HEIGHT: f32 = 150.0;
const GAP_BETWEEN_COIN_AND_BANNER: f32 = 18.0;

const COIN_FACE_COLOR: Color = Color::rgba(0.96, 0.80, 0.38, 1.0);
const COIN_RIM_COLOR: Color = Color::rgba(0.70, 0.52, 0.18, 1.0);
const COIN_INNER_RING_COLOR: Color = Color::rgba(0.80, 0.61, 0.24, 1.0);
/// The star and the X are pressed into the face: a darker fill with a light edge.
const EMBOSSED_FILL_COLOR: Color = Color::rgba(0.82, 0.62, 0.22, 1.0);
const EMBOSSED_EDGE_COLOR: Color = Color::rgba(1.0, 0.93, 0.66, 1.0);

/// A `/flip` result to show: who flipped and how it landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoinFlipAnnouncement {
    pub flipper_name: String,
    /// The flipper's player (user) id, for their profile picture; empty when unknown.
    pub flipper_id: String,
    pub side: CoinSide,
}

/// What is on the heads side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadsPicture {
    /// The flipper's profile picture: an image file, or an in-memory image's cache key.
    ProfilePicture {
        image: String,
        is_file_path: bool,
    },
    Star,
}

/// Where the coin is at a moment of its toss.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoinPose {
    /// How far it is off the table, in screen points.
    pub height: f32,
    /// How far it has turned over from lying heads up (radians; 0 and multiples of 2π are heads
    /// up, odd multiples of π tails up).
    pub flip_angle: f32,
}

/// One coin in the air (or resting, showing its banner).
#[derive(Debug, Clone)]
pub struct CoinToss {
    pub flipper_name: String,
    pub side: CoinSide,
    pub heads_picture: HeadsPicture,
    /// The flipper's seat colour, ringing the profile picture.
    pub flipper_color: Color,
    /// How far the coin turns over in all, ending on `side`.
    total_flip_angle: f32,
    started_at: f32,
    /// Set when a newer toss cut this one short.
    fading_from: Option<f32>,
}

impl CoinToss {
    pub fn new(
        announcement: &CoinFlipAnnouncement,
        heads_picture: HeadsPicture,
        flipper_color: Color,
        random: &mut dyn RandomIndexSource,
        now: f32,
    ) -> CoinToss {
        let revolution_choices = MOST_REVOLUTIONS - FEWEST_REVOLUTIONS + 1;
        let revolutions = FEWEST_REVOLUTIONS - 1 + random.random_from_one_to(revolution_choices);
        CoinToss {
            flipper_name: announcement.flipper_name.clone(),
            side: announcement.side,
            heads_picture,
            flipper_color,
            total_flip_angle: total_flip_angle(revolutions, announcement.side),
            started_at: now,
            fading_from: None,
        }
    }

    pub fn seconds_since_toss(&self, now: f32) -> f32 {
        now - self.started_at
    }

    pub fn pose(&self, now: f32) -> CoinPose {
        coin_pose(self.seconds_since_toss(now), self.total_flip_angle)
    }

    /// Whether the coin has landed and settled, so the banner shows.
    pub fn has_settled(&self, now: f32) -> bool {
        self.seconds_since_toss(now) >= SECONDS_UNTIL_RESULT
    }

    fn fade_starts_at(&self) -> f32 {
        let natural = self.started_at + SECONDS_UNTIL_RESULT + RESULT_SECONDS;
        self.fading_from.map_or(natural, |cut_short| cut_short.min(natural))
    }

    /// 1 while showing, falling to 0 over the fade.
    pub fn opacity(&self, now: f32) -> f32 {
        (1.0 - (now - self.fade_starts_at()) / FADE_SECONDS).clamp(0.0, 1.0)
    }

    fn is_finished(&self, now: f32) -> bool {
        now >= self.fade_starts_at() + FADE_SECONDS
    }
}

/// How far a coin starting heads up turns to make `revolutions` whole turns and land on `side`.
pub fn total_flip_angle(revolutions: usize, side: CoinSide) -> f32 {
    let half_turn_for_tails = if side == CoinSide::Tails { PI } else { 0.0 };
    revolutions as f32 * TAU + half_turn_for_tails
}

/// The side facing up at a flip angle.
pub fn side_facing_up(flip_angle: f32) -> CoinSide {
    if flip_angle.cos() >= 0.0 { CoinSide::Heads } else { CoinSide::Tails }
}

/// Where a coin that turns `total_flip_angle` in all is, `elapsed` seconds after the toss: up in
/// an arc while turning over, landing flat as the turning ends, then a small bounce and wobble.
pub fn coin_pose(elapsed: f32, total_flip_angle: f32) -> CoinPose {
    if elapsed < FLIGHT_SECONDS {
        let progress = (elapsed / FLIGHT_SECONDS).max(0.0);
        let height = 4.0 * FLIGHT_HEIGHT * progress * (1.0 - progress);
        // Fast off the table, slowing a little (but still turning) as it comes down.
        let turned = 0.3 * progress + 0.7 * (1.0 - (1.0 - progress).powi(2));
        return CoinPose { height, flip_angle: total_flip_angle * turned };
    }
    let landing = ((elapsed - FLIGHT_SECONDS) / LANDING_SECONDS).min(1.0);
    let dying_away = 1.0 - landing;
    CoinPose {
        height: BOUNCE_HEIGHT * (PI * landing).sin() * dying_away,
        flip_angle: total_flip_angle + WOBBLE_ANGLE * dying_away * (3.0 * PI * landing).sin(),
    }
}

/// Where the resting coin's middle and the banner's middle go, from the middle of the screen:
/// the two together centred on the screen, the coin above.
pub fn coin_and_banner_centers() -> ((f32, f32), (f32, f32)) {
    let block_height = COIN_RADIUS * 2.0 + GAP_BETWEEN_COIN_AND_BANNER + BANNER_HEIGHT;
    let block_top = -block_height / 2.0;
    let coin_center = (0.0, block_top + COIN_RADIUS);
    let banner_center = (0.0, block_top + COIN_RADIUS * 2.0 + GAP_BETWEEN_COIN_AND_BANNER + BANNER_HEIGHT / 2.0);
    (coin_center, banner_center)
}

/// The coins on screen.
#[derive(Debug, Default)]
pub struct CoinTosses {
    now: f32,
    pub tosses: Vec<CoinToss>,
}

impl CoinTosses {
    pub fn now(&self) -> f32 {
        self.now
    }

    pub fn is_empty(&self) -> bool {
        self.tosses.is_empty()
    }

    /// Moves the coins on; finished tosses are dropped.
    pub fn advance(&mut self, seconds: f32) {
        self.now += seconds.min(MAXIMUM_SECONDS_PER_FRAME);
        let now = self.now;
        self.tosses.retain(|toss| !toss.is_finished(now));
    }

    /// Tosses a coin; any coin still showing fades out.
    pub fn toss(
        &mut self,
        announcement: &CoinFlipAnnouncement,
        heads_picture: HeadsPicture,
        flipper_color: Color,
        random: &mut dyn RandomIndexSource,
    ) {
        let now = self.now;
        for earlier in &mut self.tosses {
            earlier.fading_from = Some(earlier.fading_from.map_or(now, |cut_short| cut_short.min(now)));
        }
        self.tosses.push(CoinToss::new(announcement, heads_picture, flipper_color, random, now));
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

pub fn draw_coin_tosses(frame: &mut Frame, tosses: &CoinTosses) {
    let now = tosses.now();
    let (screen_width, screen_height) = frame.ui.screen_size();
    let screen_middle = (screen_width / 2.0, screen_height / 2.0);
    let (coin_offset, banner_offset) = coin_and_banner_centers();
    let resting_center = (screen_middle.0 + coin_offset.0, screen_middle.1 + coin_offset.1);
    for toss in &tosses.tosses {
        let opacity = toss.opacity(now);
        if opacity <= 0.0 {
            continue;
        }
        let pose = toss.pose(now);
        draw_coin_shadow(frame, resting_center, pose.height, opacity);
        draw_coin(frame, toss, resting_center, &pose, opacity);
        if toss.has_settled(now) {
            let shown_for = toss.seconds_since_toss(now) - SECONDS_UNTIL_RESULT;
            let appearing = (shown_for / 0.15).clamp(0.0, 1.0);
            let banner_center = (screen_middle.0 + banner_offset.0, screen_middle.1 + banner_offset.1);
            draw_banner(frame, toss, banner_center, opacity * appearing);
        }
    }
}

/// The soft shadow on the table under the coin, smaller and fainter the higher it is.
fn draw_coin_shadow(frame: &mut Frame, resting_center: (f32, f32), height: f32, opacity: f32) {
    let shrink = 1.0 / (1.0 + height / 160.0);
    let list = frame.ui.list();
    list.push();
    list.translate(resting_center.0 + 4.0, resting_center.1 + COIN_THICKNESS * 0.8);
    list.scale(1.0, 0.92);
    list.set_color(Color::rgba(0.0, 0.0, 0.0, 0.3 * opacity * shrink));
    list.circle(DrawMode::Fill, 0.0, 0.0, COIN_RADIUS * shrink, None);
    list.pop();
}

/// The coin seen from above as it turns over end over end: each face is a circle squashed to an
/// ellipse by the turn, with the rim showing as a band on the side turned towards the viewer.
fn draw_coin(frame: &mut Frame, toss: &CoinToss, resting_center: (f32, f32), pose: &CoinPose, opacity: f32) {
    // Higher up is nearer the viewer: drawn bigger and further up the screen.
    let nearness = 1.0 + pose.height / 420.0;
    let radius = COIN_RADIUS * nearness;
    let thickness = COIN_THICKNESS * nearness;
    let center_x = resting_center.0;
    let center_y = resting_center.1 - pose.height;
    let facing = pose.flip_angle.cos();
    let squash = facing.abs().max(0.02);
    let side_up = side_facing_up(pose.flip_angle);
    // How far the visible face is shifted up or down the screen by the turn; the other face is
    // shifted the opposite way, and the rim fills the space between them.
    let face_shift = thickness / 2.0 * pose.flip_angle.sin() * facing.signum();
    let rim_steps = 8;
    for step in 0..=rim_steps {
        let fraction = step as f32 / rim_steps as f32;
        let y = center_y - face_shift + 2.0 * face_shift * fraction;
        let list = frame.ui.list();
        list.set_color(shaded(COIN_RIM_COLOR, 0.8 + 0.2 * fraction).with_alpha_multiplied(opacity));
        draw_ellipse(list, DrawMode::Fill, center_x, y, radius, radius * squash);
    }
    // The face catches the light when it faces the viewer.
    let brightness = 0.72 + 0.28 * facing.abs();
    let face_y = center_y + face_shift;
    {
        let list = frame.ui.list();
        list.set_color(shaded(COIN_FACE_COLOR, brightness).with_alpha_multiplied(opacity));
        draw_ellipse(list, DrawMode::Fill, center_x, face_y, radius, radius * squash);
        list.set_color(shaded(COIN_INNER_RING_COLOR, brightness).with_alpha_multiplied(opacity));
        list.set_line_width(2.0);
        draw_ellipse(list, DrawMode::Line, center_x, face_y, radius * 0.88, radius * 0.88 * squash);
        list.set_line_width(1.0);
    }
    // What is on the face, squashed (and, on the far half of a turn, upside down) with it.
    let face = FaceOnScreen { center_x, center_y: face_y, radius, vertical_scale: facing.signum() * squash };
    match (side_up, &toss.heads_picture) {
        (CoinSide::Heads, HeadsPicture::ProfilePicture { image, .. }) => {
            if !draw_profile_picture(frame, &face, image, toss.flipper_color, brightness, opacity) {
                draw_embossed_shape(frame, &face, &star_outline(), brightness, opacity);
            }
        }
        (CoinSide::Heads, HeadsPicture::Star) => {
            draw_embossed_shape(frame, &face, &star_outline(), brightness, opacity)
        }
        (CoinSide::Tails, _) => draw_embossed_shape(frame, &face, &x_outline(), brightness, opacity),
    }
}

/// Where a coin face is drawn: shapes are given in coin radii from its middle.
struct FaceOnScreen {
    center_x: f32,
    center_y: f32,
    radius: f32,
    /// The turn's squash (negative when the face is upside down).
    vertical_scale: f32,
}

impl FaceOnScreen {
    /// Draws with coin radii as units, centred on the face.
    fn transform(&self, list: &mut crate::graphics::draw_list::DrawList) {
        list.translate(self.center_x, self.center_y);
        list.scale(self.radius, self.radius * self.vertical_scale);
    }
}

fn draw_ellipse(
    list: &mut crate::graphics::draw_list::DrawList,
    mode: DrawMode,
    center_x: f32,
    center_y: f32,
    radius_x: f32,
    radius_y: f32,
) {
    list.push();
    list.translate(center_x, center_y);
    list.scale(1.0, radius_y / radius_x);
    list.circle(mode, 0.0, 0.0, radius_x, None);
    list.pop();
}

/// The flipper's profile picture in a circle ringed in their seat colour. Returns false when the
/// picture isn't loaded (yet), so the star shows instead.
fn draw_profile_picture(
    frame: &mut Frame,
    face: &FaceOnScreen,
    image: &str,
    flipper_color: Color,
    brightness: f32,
    opacity: f32,
) -> bool {
    let Some(texture) = frame.images.get(image) else { return false };
    const PICTURE_RADIUS: f32 = 0.72;
    let list = frame.ui.list();
    list.push();
    face.transform(list);
    list.stencil(1, |list| list.circle(DrawMode::Fill, 0.0, 0.0, PICTURE_RADIUS, None));
    list.set_stencil_test(Some((StencilCompare::Greater, 0)));
    // Covers the circle, cropping the longer side as profile pictures are shown elsewhere.
    let scale = (2.0 * PICTURE_RADIUS) / texture.width.min(texture.height);
    list.set_color(shaded(Color::WHITE, 0.6 + 0.4 * brightness).with_alpha_multiplied(opacity));
    list.draw_texture(texture, None, 0.0, 0.0, 0.0, scale, scale, texture.width / 2.0, texture.height / 2.0);
    list.set_stencil_test(None);
    list.pop();
    // The ring is drawn without the squashing transform so its width stays even.
    let ring_radius_x = face.radius * PICTURE_RADIUS;
    let ring_radius_y = ring_radius_x * face.vertical_scale.abs();
    let list = frame.ui.list();
    list.set_color(flipper_color.with_alpha_multiplied(opacity));
    list.set_line_width(4.0);
    draw_ellipse(list, DrawMode::Line, face.center_x, face.center_y, ring_radius_x, ring_radius_y.max(0.01));
    list.set_line_width(1.0);
    true
}

/// A shape pressed into the face: a darker fill with a light edge. `outline` is in coin radii.
fn draw_embossed_shape(frame: &mut Frame, face: &FaceOnScreen, outline: &[(f32, f32)], brightness: f32, opacity: f32) {
    let on_screen: Vec<(f32, f32)> = outline
        .iter()
        .map(|&(x, y)| (face.center_x + x * face.radius, face.center_y + y * face.radius * face.vertical_scale))
        .collect();
    // A fan from the middle fills these star-shaped outlines (a polygon fill is a fan from its
    // first point, so it needs a convex shape or a point every edge can be seen from).
    let mut fan = vec![face.center_x, face.center_y];
    for &(x, y) in on_screen.iter().chain(on_screen.first()) {
        fan.extend([x, y]);
    }
    let edge: Vec<f32> = on_screen.iter().chain(on_screen.first()).flat_map(|&(x, y)| [x, y]).collect();
    let list = frame.ui.list();
    list.set_color(shaded(EMBOSSED_FILL_COLOR, brightness).with_alpha_multiplied(opacity));
    list.polygon(DrawMode::Fill, &fan);
    list.set_color(shaded(EMBOSSED_EDGE_COLOR, brightness).with_alpha_multiplied(opacity));
    list.set_line_width(2.5);
    list.set_smooth_lines(true);
    list.line(&edge);
    list.set_line_width(1.0);
}

/// A five-pointed star, point up, in coin radii.
pub fn star_outline() -> Vec<(f32, f32)> {
    const OUTER_RADIUS: f32 = 0.62;
    const INNER_RADIUS: f32 = OUTER_RADIUS * 0.42;
    (0..10)
        .map(|index| {
            let radius = if index % 2 == 0 { OUTER_RADIUS } else { INNER_RADIUS };
            let angle = -PI / 2.0 + index as f32 * PI / 5.0;
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect()
}

/// A bold X (two crossed bars), in coin radii, sized to match the star.
pub fn x_outline() -> Vec<(f32, f32)> {
    const ARM_REACH: f32 = 0.5;
    const HALF_BAR_WIDTH: f32 = 0.13;
    // A plus sign's outline, turned 45°.
    let plus = [
        (HALF_BAR_WIDTH, -ARM_REACH),
        (HALF_BAR_WIDTH, -HALF_BAR_WIDTH),
        (ARM_REACH, -HALF_BAR_WIDTH),
        (ARM_REACH, HALF_BAR_WIDTH),
        (HALF_BAR_WIDTH, HALF_BAR_WIDTH),
        (HALF_BAR_WIDTH, ARM_REACH),
        (-HALF_BAR_WIDTH, ARM_REACH),
        (-HALF_BAR_WIDTH, HALF_BAR_WIDTH),
        (-ARM_REACH, HALF_BAR_WIDTH),
        (-ARM_REACH, -HALF_BAR_WIDTH),
        (-HALF_BAR_WIDTH, -HALF_BAR_WIDTH),
        (-HALF_BAR_WIDTH, -ARM_REACH),
    ];
    let (sin, cos) = (PI / 4.0).sin_cos();
    plus.iter().map(|&(x, y)| (x * cos - y * sin, x * sin + y * cos)).collect()
}

/// The flipper's name, the side large, and "flipped a coin".
fn draw_banner(frame: &mut Frame, toss: &CoinToss, center: (f32, f32), opacity: f32) {
    let (x, y) = (center.0 - BANNER_WIDTH / 2.0, center.1 - BANNER_HEIGHT / 2.0);
    frame.fill_rect(x, y, BANNER_WIDTH, BANNER_HEIGHT, 16.0, fixed::OVERLAY_PANEL.with_alpha_multiplied(opacity));
    let white = Color::rgba(1.0, 1.0, 1.0, opacity);
    let faint = Color::rgba(1.0, 1.0, 1.0, 0.6 * opacity);
    let name_options =
        TextOptions::new().size(20.0).medium().color(white).width(BANNER_WIDTH - 32.0).centered().ellipsis();
    frame.text(&toss.flipper_name, x + 16.0, y + 14.0, name_options);
    let side_options = TextOptions::new().size(56.0).bold().color(white).width(BANNER_WIDTH).centered();
    frame.text(toss.side.label(), x, y + 44.0, side_options);
    let label_options = TextOptions::new().size(16.0).color(faint).width(BANNER_WIDTH).centered();
    frame.text("flipped a coin", x, y + BANNER_HEIGHT - 32.0, label_options);
}

fn shaded(color: Color, brightness: f32) -> Color {
    Color::rgba(
        (color.red * brightness).min(1.0),
        (color.green * brightness).min(1.0),
        (color.blue * brightness).min(1.0),
        color.alpha,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_coin_lands_on_the_side_that_was_flipped() {
        for revolutions in FEWEST_REVOLUTIONS..=MOST_REVOLUTIONS {
            for side in [CoinSide::Heads, CoinSide::Tails] {
                let total = total_flip_angle(revolutions, side);
                assert_eq!(side_facing_up(coin_pose(FLIGHT_SECONDS, total).flip_angle), side);
                assert_eq!(side_facing_up(coin_pose(SECONDS_UNTIL_RESULT + 1.0, total).flip_angle), side);
            }
        }
    }

    #[test]
    fn it_turns_over_at_least_six_times() {
        assert!(total_flip_angle(FEWEST_REVOLUTIONS, CoinSide::Heads) >= 6.0 * TAU);
    }

    #[test]
    fn it_leaves_the_table_and_comes_back_down() {
        let total = total_flip_angle(6, CoinSide::Heads);
        assert_eq!(coin_pose(0.0, total).height, 0.0);
        assert!(coin_pose(FLIGHT_SECONDS / 2.0, total).height > 200.0);
        assert!(coin_pose(FLIGHT_SECONDS - 0.001, total).height < 2.0);
        assert!(coin_pose(SECONDS_UNTIL_RESULT, total).height.abs() < 0.001);
    }

    #[test]
    fn it_keeps_turning_the_same_way_in_the_air() {
        let total = total_flip_angle(7, CoinSide::Tails);
        let mut previous = coin_pose(0.0, total).flip_angle;
        for step in 1..=100 {
            let angle = coin_pose(FLIGHT_SECONDS * step as f32 / 100.0, total).flip_angle;
            assert!(angle > previous);
            previous = angle;
        }
    }

    #[test]
    fn the_banner_sits_under_the_coin_and_both_are_centred() {
        let (coin, banner) = coin_and_banner_centers();
        let top = coin.1 - COIN_RADIUS;
        let bottom = banner.1 + BANNER_HEIGHT / 2.0;
        assert!((top + bottom).abs() < 0.001, "centred on the screen");
        assert!(banner.1 - BANNER_HEIGHT / 2.0 > coin.1 + COIN_RADIUS);
    }

    #[test]
    fn a_newer_toss_fades_the_older_one() {
        let announcement =
            CoinFlipAnnouncement { flipper_name: "Ann".into(), flipper_id: "a".into(), side: CoinSide::Heads };
        let mut random = gametable_core::util::SystemRandom;
        let mut tosses = CoinTosses::default();
        tosses.toss(&announcement, HeadsPicture::Star, Color::WHITE, &mut random);
        tosses.advance(0.5);
        tosses.toss(&announcement, HeadsPicture::Star, Color::WHITE, &mut random);
        for _ in 0..20 {
            tosses.advance(1.0 / 30.0);
        }
        assert_eq!(tosses.tosses.len(), 1, "the first coin faded out");
    }
}
