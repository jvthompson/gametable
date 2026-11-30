//! Thrown dice and the result banner, over time.
//!
//! Positions are measured from the middle of the screen, so the dice and banner stay centred if
//! the window changes size mid-throw.
//!
//! Every client gets the same results (from the chat line) but throws them its own way: where the
//! dice come from, how they tumble and where they land are picked locally. Each die lands at its
//! own random spot, turned so the face with its result is towards the viewer; then the dice slide
//! together into a row under the banner.

use gametable_core::dice::DiceRoll;
use gametable_core::util::RandomIndexSource;

use super::math::{Rotation, Vector3};
use super::shapes::DieShape;
use crate::graphics::draw_list::Color;

/// From the throw until the dice land where they fell.
pub const ROLLING_SECONDS: f32 = 1.6;
/// The end of the roll, over which each die turns to show its result.
const SETTLING_SECONDS: f32 = 0.6;
/// How long the dice lie where they fell before gathering.
pub const PAUSE_SECONDS: f32 = 0.35;
/// Sliding from where they fell into a row under the banner.
pub const GATHERING_SECONDS: f32 = 0.55;
/// From the throw until each die is back in its place (or in the row under the banner).
pub const SECONDS_UNTIL_GATHERED: f32 = ROLLING_SECONDS + PAUSE_SECONDS + GATHERING_SECONDS;
/// How long the dice and banner stay once the dice have stopped.
pub const RESULT_SECONDS: f32 = 3.0;
pub const FADE_SECONDS: f32 = 0.3;
/// The most one frame moves the dice on.
const MAXIMUM_SECONDS_PER_FRAME: f32 = 1.0 / 30.0;

/// The direction a resting die's result face points: towards the viewer and a little up the
/// screen, as if looking down at a table, so the die's other faces show too.
fn resting_face_direction() -> Vector3 {
    Vector3::new(0.0, -0.35, -1.0).normalized()
}

/// One die in a throw.
#[derive(Debug, Clone)]
pub struct ThrownDie {
    pub result: u32,
    start: (f32, f32),
    /// Where it falls, somewhere random on the table.
    landing: (f32, f32),
    /// Its place in the row it gathers into.
    gathered: (f32, f32),
    bounce_height: f32,
    bounce_count: f32,
    spin_axis: Vector3,
    spin_angle: f32,
    start_rotation: Rotation,
    resting_rotation: Rotation,
}

/// Where a die is at a moment of its throw.
#[derive(Debug, Clone, Copy)]
pub struct DiePose {
    /// On the table, under the die (from the middle of the screen).
    pub ground_x: f32,
    pub ground_y: f32,
    /// How far it is off the table, in pixels.
    pub height: f32,
    pub rotation: Rotation,
}

/// One `/roll`: its dice (none for sizes that aren't drawn) and its banner.
#[derive(Debug, Clone)]
pub struct DiceThrow {
    pub roller_name: String,
    pub roll: DiceRoll,
    pub shape: Option<DieShape>,
    pub dice: Vec<ThrownDie>,
    /// Each die's size on screen: the distance from its middle to its furthest corner.
    pub die_radius: f32,
    pub die_color: Color,
    /// Where the banner's middle goes, from the middle of the screen.
    pub banner_center: (f32, f32),
    started_at: f32,
    /// Set when a newer roll cut this one short.
    fading_from: Option<f32>,
}

impl DiceThrow {
    /// Seconds from the throw until the dice have gathered and the banner shows (0 when there
    /// are no dice to throw).
    pub fn seconds_until_result(&self) -> f32 {
        if self.dice.is_empty() { 0.0 } else { ROLLING_SECONDS + PAUSE_SECONDS + GATHERING_SECONDS }
    }

    pub fn seconds_since_throw(&self, now: f32) -> f32 {
        now - self.started_at
    }

    /// Whether the dice have gathered, so the banner shows.
    pub fn has_settled(&self, now: f32) -> bool {
        self.seconds_since_throw(now) >= self.seconds_until_result()
    }

    fn fade_starts_at(&self) -> f32 {
        let natural = self.started_at + self.seconds_until_result() + RESULT_SECONDS;
        self.fading_from.map_or(natural, |cut_short| cut_short.min(natural))
    }

    /// 1 while showing, falling to 0 over the fade.
    pub fn opacity(&self, now: f32) -> f32 {
        (1.0 - (now - self.fade_starts_at()) / FADE_SECONDS).clamp(0.0, 1.0)
    }

    fn is_finished(&self, now: f32) -> bool {
        now >= self.fade_starts_at() + FADE_SECONDS
    }

    pub fn pose(&self, die: &ThrownDie, now: f32) -> DiePose {
        die.pose_after(self.seconds_since_throw(now), die.gathered)
    }
}

impl ThrownDie {
    /// How far through sliding to its final place it is, 0 to 1 (eased).
    pub fn gathering_progress(elapsed: f32) -> f32 {
        smoothstep(((elapsed - ROLLING_SECONDS - PAUSE_SECONDS) / GATHERING_SECONDS).clamp(0.0, 1.0))
    }

    /// Where the die is `elapsed` seconds after the throw, sliding over to `gathered` at the end.
    pub fn pose_after(&self, elapsed: f32, gathered: (f32, f32)) -> DiePose {
        let die = self;
        let progress = (elapsed / ROLLING_SECONDS).clamp(0.0, 1.0);
        let travelled = ease_out_cubic(progress);
        let bounces = (std::f32::consts::PI * die.bounce_count * travelled).sin().abs();
        let mut height = die.bounce_height * bounces * (1.0 - travelled).powf(1.5);
        let mut ground_x = die.start.0 + (die.landing.0 - die.start.0) * travelled;
        let mut ground_y = die.start.1 + (die.landing.1 - die.start.1) * travelled;
        let gathering = ThrownDie::gathering_progress(elapsed);
        if gathering > 0.0 {
            ground_x = die.landing.0 + (gathered.0 - die.landing.0) * gathering;
            ground_y = die.landing.1 + (gathered.1 - die.landing.1) * gathering;
            // A little hop as it slides over.
            height = (std::f32::consts::PI * gathering).sin() * 14.0;
        }
        let tumbling = Rotation::about_axis(die.spin_axis, die.spin_angle * travelled).after(die.start_rotation);
        let settling = ((elapsed - (ROLLING_SECONDS - SETTLING_SECONDS)) / SETTLING_SECONDS).clamp(0.0, 1.0);
        let rotation = tumbling.towards(die.resting_rotation, smoothstep(settling));
        DiePose { ground_x, ground_y, height, rotation }
    }
}

/// The throws on screen.
#[derive(Debug, Default)]
pub struct DiceTray {
    now: f32,
    pub throws: Vec<DiceThrow>,
}

impl DiceTray {
    pub fn now(&self) -> f32 {
        self.now
    }

    pub fn is_empty(&self) -> bool {
        self.throws.is_empty()
    }

    /// Moves the dice on. A slow frame (loading, a hitch) counts as at most 1/30 s, so a throw
    /// slows down rather than skipping to its end.
    pub fn advance(&mut self, seconds: f32) {
        self.now += seconds.min(MAXIMUM_SECONDS_PER_FRAME);
        let now = self.now;
        self.throws.retain(|throw| !throw.is_finished(now));
    }

    /// Throws a roll on a screen of this size; any roll still showing fades out.
    pub fn throw(
        &mut self,
        roller_name: &str,
        roll: DiceRoll,
        die_color: Color,
        screen_size: (f32, f32),
        random: &mut dyn RandomIndexSource,
    ) {
        let now = self.now;
        for earlier in &mut self.throws {
            earlier.fading_from = Some(earlier.fading_from.map_or(now, |cut_short| cut_short.min(now)));
        }
        let shape = DieShape::for_sides(roll.sides);
        let die_radius = die_radius_for_count(roll.count());
        let layout = lay_out_resting_places(roll.count(), die_radius, screen_size);
        let dice = match &shape {
            Some(shape) => {
                let edge = ThrowEdge::pick(random);
                let landings = scatter_landings(roll.count(), die_radius, screen_size, random);
                roll.results
                    .iter()
                    .zip(landings)
                    .zip(&layout.resting_places)
                    .map(|((&result, landing), &gathered)| {
                        let places = DiePlaces { landing, gathered };
                        throw_one_die(shape, result, places, die_radius, edge, screen_size, random)
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        self.throws.push(DiceThrow {
            roller_name: roller_name.to_string(),
            roll,
            shape,
            dice,
            die_radius,
            die_color,
            banner_center: layout.banner_center,
            started_at: now,
            fading_from: None,
        });
    }
}

/// Fewer dice are drawn bigger.
pub fn die_radius_for_count(count: usize) -> f32 {
    match count {
        0..=4 => 60.0,
        5..=8 => 51.0,
        9..=12 => 42.0,
        _ => 36.0,
    }
}

/// Random spots across the middle of the table, kept apart so the dice don't land on each other
/// (as far as a few tries allow).
pub fn scatter_landings(
    count: usize,
    die_radius: f32,
    screen_size: (f32, f32),
    random: &mut dyn RandomIndexSource,
) -> Vec<(f32, f32)> {
    let reach_x = ((screen_size.0 / 2.0 - die_radius * 2.0) * 0.8).max(0.0);
    let reach_y = ((screen_size.1 / 2.0 - die_radius * 2.0) * 0.75).max(0.0);
    let apart = die_radius * 2.4;
    let mut landings: Vec<(f32, f32)> = Vec::with_capacity(count);
    for _ in 0..count {
        let mut best = (0.0, 0.0);
        let mut best_gap = f32::MIN;
        for _ in 0..40 {
            let candidate = (random_between(random, -reach_x, reach_x), random_between(random, -reach_y, reach_y));
            let gap = landings
                .iter()
                .map(|other| ((other.0 - candidate.0).powi(2) + (other.1 - candidate.1).powi(2)).sqrt())
                .fold(f32::MAX, f32::min);
            if gap > best_gap {
                (best, best_gap) = (candidate, gap);
            }
            if gap >= apart {
                break;
            }
        }
        landings.push(best);
    }
    landings
}

/// The banner's height, so the dice can rest below it.
pub const BANNER_HEIGHT: f32 = 150.0;

struct RestingLayout {
    resting_places: Vec<(f32, f32)>,
    banner_center: (f32, f32),
}

/// The banner in the middle of the screen, the dice in even rows below it (moved up if they
/// would run off the bottom).
fn lay_out_resting_places(count: usize, die_radius: f32, screen_size: (f32, f32)) -> RestingLayout {
    let (_, screen_height) = screen_size;
    let spacing = die_radius * 2.5;
    let rows = count.div_ceil(10).max(1);
    let per_row = count.div_ceil(rows).max(1);
    let block_height = (rows - 1) as f32 * spacing + die_radius * 2.0;
    let mut banner_center_y = 0.0;
    let mut block_top = BANNER_HEIGHT / 2.0 + 24.0;
    let overflow = block_top + block_height + 24.0 - screen_height / 2.0;
    if overflow > 0.0 {
        banner_center_y -= overflow;
        block_top -= overflow;
    }
    let mut resting_places = Vec::with_capacity(count);
    for index in 0..count {
        let (row, column) = (index / per_row, index % per_row);
        let in_this_row = per_row.min(count - row * per_row);
        let row_width = (in_this_row - 1) as f32 * spacing;
        let x = -row_width / 2.0 + column as f32 * spacing;
        let y = block_top + die_radius + row as f32 * spacing;
        resting_places.push((x, y));
    }
    RestingLayout { resting_places, banner_center: (0.0, banner_center_y) }
}

/// The screen edge a throw comes in from.
#[derive(Debug, Clone, Copy)]
pub enum ThrowEdge {
    Left,
    Right,
    Bottom,
}

impl ThrowEdge {
    pub fn pick(random: &mut dyn RandomIndexSource) -> ThrowEdge {
        match random.random_from_one_to(3) {
            1 => ThrowEdge::Left,
            2 => ThrowEdge::Right,
            _ => ThrowEdge::Bottom,
        }
    }
}

/// Where a die lands, then where it gathers to.
pub struct DiePlaces {
    pub landing: (f32, f32),
    pub gathered: (f32, f32),
}

pub fn throw_one_die(
    shape: &DieShape,
    result: u32,
    places: DiePlaces,
    die_radius: f32,
    edge: ThrowEdge,
    screen_size: (f32, f32),
    random: &mut dyn RandomIndexSource,
) -> ThrownDie {
    let (half_width, half_height) = (screen_size.0 / 2.0, screen_size.1 / 2.0);
    let target = places.landing;
    let outside = die_radius * 2.0;
    let start = match edge {
        ThrowEdge::Left => (-half_width - outside, target.1 + random_between(random, -160.0, 160.0)),
        ThrowEdge::Right => (half_width + outside, target.1 + random_between(random, -160.0, 160.0)),
        ThrowEdge::Bottom => (target.0 + random_between(random, -200.0, 200.0), half_height + outside),
    };
    let start_rotation = Rotation::about_axis(random_direction(random), random_between(random, 0.0, 6.3));
    ThrownDie {
        result,
        start,
        landing: places.landing,
        gathered: places.gathered,
        bounce_height: random_between(random, 70.0, 130.0),
        bounce_count: random_between(random, 2.5, 3.5),
        spin_axis: random_direction(random),
        spin_angle: random_between(random, 9.0, 16.0),
        start_rotation,
        resting_rotation: resting_rotation_showing(shape, result, random),
    }
}

/// A rotation that puts the face with `result` towards the viewer with its number upright,
/// give or take a small random turn.
fn resting_rotation_showing(shape: &DieShape, result: u32, random: &mut dyn RandomIndexSource) -> Rotation {
    rotation_showing_face(shape, result, random_between(random, -0.35, 0.35))
}

/// A rotation that puts the face numbered `face_number` towards the viewer (and a little up the
/// screen) with its contents upright, then turned `twist` radians.
pub fn rotation_showing_face(shape: &DieShape, face_number: u32, twist: f32) -> Rotation {
    let Some(face) = shape.face_with_number(face_number) else { return Rotation::IDENTITY };
    let facing = resting_face_direction();
    let turn_towards_viewer = Rotation::between(face.normal, facing);
    let up_now = turn_towards_viewer.rotate(face.text_up);
    let upright = (Vector3::SCREEN_UP - facing * Vector3::SCREEN_UP.dot(facing)).normalized();
    let angle_to_upright = up_now.cross(upright).dot(facing).atan2(up_now.dot(upright));
    Rotation::about_axis(facing, angle_to_upright + twist).after(turn_towards_viewer)
}

fn random_fraction(random: &mut dyn RandomIndexSource) -> f32 {
    (random.random_from_one_to(1_000_001) - 1) as f32 / 1_000_000.0
}

fn random_between(random: &mut dyn RandomIndexSource, low: f32, high: f32) -> f32 {
    low + (high - low) * random_fraction(random)
}

fn random_direction(random: &mut dyn RandomIndexSource) -> Vector3 {
    loop {
        let candidate = Vector3::new(
            random_between(random, -1.0, 1.0),
            random_between(random, -1.0, 1.0),
            random_between(random, -1.0, 1.0),
        );
        let length = candidate.length();
        if (0.1..=1.0).contains(&length) {
            return candidate.normalized();
        }
    }
}

fn ease_out_cubic(progress: f32) -> f32 {
    1.0 - (1.0 - progress).powi(3)
}

fn smoothstep(progress: f32) -> f32 {
    progress * progress * (3.0 - 2.0 * progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gametable_core::util::ParkMillerRandom;

    /// Frame by frame at 60 frames a second.
    fn advance_by(tray: &mut DiceTray, seconds: f32) {
        for _ in 0..(seconds * 60.0).ceil() as usize {
            tray.advance(1.0 / 60.0);
        }
    }

    #[test]
    fn a_slow_frame_slows_the_throw_instead_of_skipping_it() {
        let mut tray = tray_with(DiceRoll { sides: 6, results: vec![3] });
        tray.advance(5.0);
        assert!(!tray.throws[0].has_settled(tray.now()), "still rolling after one long frame");
    }

    fn tray_with(roll: DiceRoll) -> DiceTray {
        let mut tray = DiceTray::default();
        let mut random = ParkMillerRandom::with_seed(11);
        tray.throw("Ann", roll, Color::WHITE, (1280.0, 720.0), &mut random);
        tray
    }

    #[test]
    fn every_die_comes_to_rest_showing_its_result() {
        for sides in [4, 6, 8, 10, 12, 20] {
            let results: Vec<u32> = (1..=sides).collect();
            let tray = tray_with(DiceRoll { sides, results: results.clone() });
            let throw = &tray.throws[0];
            let shape = throw.shape.as_ref().expect("a shape");
            for die in &throw.dice {
                for moment in [ROLLING_SECONDS, throw.seconds_until_result()] {
                    let pose = throw.pose(die, moment);
                    assert!(pose.height.abs() < 1e-3, "d{sides} is on the table");
                    let towards_viewer = shape
                        .faces
                        .iter()
                        .min_by(|a, b| pose.rotation.rotate(a.normal).z.total_cmp(&pose.rotation.rotate(b.normal).z))
                        .expect("a face");
                    assert_eq!(towards_viewer.number, die.result, "d{sides}");
                }
            }
        }
    }

    #[test]
    fn dice_land_scattered_then_gather_on_screen_below_the_banner() {
        let tray = tray_with(DiceRoll { sides: 6, results: vec![1; 20] });
        let throw = &tray.throws[0];
        let on_screen =
            |pose: &DiePose| (-640.0..=640.0).contains(&pose.ground_x) && (-360.0..=360.0).contains(&pose.ground_y);
        let landed: Vec<DiePose> = throw.dice.iter().map(|die| throw.pose(die, ROLLING_SECONDS)).collect();
        assert!(landed.iter().all(on_screen), "they land on screen");
        let highest = landed.iter().map(|pose| pose.ground_y).fold(f32::MAX, f32::min);
        assert!(highest < throw.banner_center.1, "some land above the banner, not already in its row");
        for die in &throw.dice {
            let pose = throw.pose(die, throw.seconds_until_result());
            assert!(on_screen(&pose));
            assert!(pose.ground_y > throw.banner_center.1 + BANNER_HEIGHT / 2.0, "gathered below the banner");
        }
    }

    #[test]
    fn a_throw_shows_its_result_then_goes_and_a_new_one_cuts_it_short() {
        let mut tray = tray_with(DiceRoll { sides: 6, results: vec![3] });
        advance_by(&mut tray, ROLLING_SECONDS + 0.01);
        assert!(!tray.throws[0].has_settled(tray.now()), "landed but not yet gathered");
        advance_by(&mut tray, PAUSE_SECONDS + GATHERING_SECONDS);
        assert!(tray.throws[0].has_settled(tray.now()));
        advance_by(&mut tray, RESULT_SECONDS + FADE_SECONDS);
        assert!(tray.is_empty(), "gone after the result and fade");

        let mut tray = tray_with(DiceRoll { sides: 100, results: vec![42] });
        assert!(tray.throws[0].dice.is_empty() && tray.throws[0].has_settled(tray.now()), "d100: banner only");
        let mut random = ParkMillerRandom::with_seed(3);
        tray.throw("Bea", DiceRoll { sides: 6, results: vec![2] }, Color::WHITE, (1280.0, 720.0), &mut random);
        advance_by(&mut tray, FADE_SECONDS + 0.01);
        assert_eq!(tray.throws.len(), 1, "the earlier roll faded out");
        assert_eq!(tray.throws[0].roller_name, "Bea");
    }
}
