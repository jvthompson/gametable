//! Table pings (GameTable addition): Tab + click taps the table to draw every player's attention
//! to a spot. Three translucent rings expand from it in the pinger's colour and a light knock
//! plays. Starting an arrow pings its start, since an arrow begins with the same Tab + press.

use crate::app::Frame;
use crate::graphics::draw_list::Color;
use crate::graphics::tessellation::DrawMode;
use crate::sound::SoundEffect;
use crate::table::TableAction;
use crate::table::screen::TableScreen;

/// How many rings one ping draws.
const RING_COUNT: usize = 3;
/// Seconds between one ring starting and the next.
const SECONDS_BETWEEN_RINGS: f64 = 0.2;
/// Seconds each ring takes to expand and fade away.
const RING_LIFETIME_SECONDS: f64 = 0.9;
/// Ring radius (screen points) when it appears and when it has fully expanded.
const RING_START_RADIUS: f32 = 4.0;
const RING_END_RADIUS: f32 = 56.0;
/// How opaque a ring's outline and its filled disc are when the ring appears.
const RING_OUTLINE_START_ALPHA: f32 = 0.8;
const RING_FILL_START_ALPHA: f32 = 0.22;
const RING_OUTLINE_WIDTH: f32 = 3.0;
/// More pings than this at once (someone tapping rapidly) drop the oldest.
const MAX_SHOWING_PINGS: usize = 16;

/// A ping whose rings are on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ShowingTablePing {
    pub player_id: String,
    /// Where on the table, as fractions of the table as the first seat sees it.
    pub fraction_x: f64,
    pub fraction_y: f64,
    /// `frame.time` when the ping began.
    pub started_at: f64,
}

/// One ring of a ping at a moment: its radius and how opaque it is (0 = gone).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingAppearance {
    pub radius: f32,
    pub opacity: f32,
}

/// The ring `ring_index` of a ping `seconds_since_ping` after it began, or `None` while that ring
/// hasn't started yet or has already faded out.
pub fn ring_appearance(ring_index: usize, seconds_since_ping: f64) -> Option<RingAppearance> {
    let seconds_since_ring_started = seconds_since_ping - ring_index as f64 * SECONDS_BETWEEN_RINGS;
    if !(0.0..RING_LIFETIME_SECONDS).contains(&seconds_since_ring_started) {
        return None;
    }
    let progress = (seconds_since_ring_started / RING_LIFETIME_SECONDS) as f32;
    // Eases out: the ring bursts outwards, then slows as it fades.
    let eased_progress = 1.0 - (1.0 - progress).powi(3);
    Some(RingAppearance {
        radius: RING_START_RADIUS + (RING_END_RADIUS - RING_START_RADIUS) * eased_progress,
        opacity: 1.0 - progress,
    })
}

/// Whether every ring of a ping has faded out.
pub fn ping_has_finished(seconds_since_ping: f64) -> bool {
    seconds_since_ping >= (RING_COUNT - 1) as f64 * SECONDS_BETWEEN_RINGS + RING_LIFETIME_SECONDS
}

impl TableScreen {
    /// This player pinged the table at a world point: show it here and tell the other players.
    pub(super) fn ping_table_at(&mut self, frame: &mut Frame, world_point: (f32, f32)) {
        let (fraction_x, fraction_y) = self.world_to_canonical(world_point.0, world_point.1);
        let player_id = self.acting_player_id.clone();
        self.start_showing_table_ping(frame, ShowingTablePing { player_id, fraction_x, fraction_y, started_at: 0.0 });
        self.perform(TableAction::PingTable { fraction_x, fraction_y });
    }

    /// Shows the pings other players sent since the last frame.
    pub(super) fn show_received_table_pings(&mut self, frame: &mut Frame) {
        let received = self.backend_mut().session_mut().take_table_pings_to_show();
        for ping in received {
            if ping.player_id == self.acting_player_id {
                continue;
            }
            let showing = ShowingTablePing {
                player_id: ping.player_id,
                fraction_x: ping.fraction_x,
                fraction_y: ping.fraction_y,
                started_at: 0.0,
            };
            self.start_showing_table_ping(frame, showing);
        }
    }

    fn start_showing_table_ping(&mut self, frame: &mut Frame, mut ping: ShowingTablePing) {
        ping.started_at = frame.time;
        if self.table_pings_showing.len() >= MAX_SHOWING_PINGS {
            self.table_pings_showing.remove(0);
        }
        self.table_pings_showing.push(ping);
        frame.sounds.play(SoundEffect::Knock);
    }

    /// The expanding rings of every ping still showing (finished pings are dropped).
    pub(super) fn draw_table_pings(&mut self, frame: &mut Frame) {
        let now = frame.time;
        self.table_pings_showing.retain(|ping| !ping_has_finished(now - ping.started_at));
        for ping in &self.table_pings_showing {
            let (center_x, center_y) = self.to_screen(ping.fraction_x, ping.fraction_y);
            let player_color = self.arrow_color(Some(&ping.player_id));
            for ring_index in 0..RING_COUNT {
                let Some(ring) = ring_appearance(ring_index, now - ping.started_at) else { continue };
                let fill_color = Color { alpha: RING_FILL_START_ALPHA * ring.opacity, ..player_color };
                let outline_color = Color { alpha: RING_OUTLINE_START_ALPHA * ring.opacity, ..player_color };
                let list = frame.ui.list();
                list.set_color(fill_color);
                list.circle(DrawMode::Fill, center_x, center_y, ring.radius, None);
                list.set_color(outline_color);
                list.set_line_width(RING_OUTLINE_WIDTH);
                list.circle(DrawMode::Line, center_x, center_y, ring.radius, None);
                list.set_line_width(1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_start_one_after_another() {
        assert!(ring_appearance(0, 0.0).is_some());
        assert!(ring_appearance(1, 0.1).is_none(), "the second ring waits for its turn");
        assert!(ring_appearance(1, SECONDS_BETWEEN_RINGS + 0.01).is_some());
        assert!(ring_appearance(2, 2.0 * SECONDS_BETWEEN_RINGS + 0.01).is_some());
    }

    #[test]
    fn a_ring_grows_and_fades_over_its_lifetime() {
        let early = ring_appearance(0, 0.1).unwrap();
        let late = ring_appearance(0, 0.8).unwrap();
        assert!(late.radius > early.radius);
        assert!(late.opacity < early.opacity);
        assert!(late.radius <= RING_END_RADIUS);
        assert!(ring_appearance(0, RING_LIFETIME_SECONDS).is_none(), "gone once its lifetime is over");
    }

    #[test]
    fn a_ping_finishes_after_its_last_ring_fades() {
        let last_ring_ends = 2.0 * SECONDS_BETWEEN_RINGS + RING_LIFETIME_SECONDS;
        assert!(!ping_has_finished(last_ring_ends - 0.01));
        assert!(ring_appearance(2, last_ring_ends - 0.01).is_some());
        assert!(ping_has_finished(last_ring_ends));
    }
}
