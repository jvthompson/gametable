//! The progress tray: background work (shrinking art, converting to WebP, adding a set, asking for
//! suggestions) shows a small card at the bottom right instead of a dialog, so the editor stays
//! usable while it runs. Each kind of work has its own slot so two can show at once.
//!
//! Work that changes files in the game folder must not overlap, so each such job marks itself with
//! [`mark_file_job`], and a job about to start asks [`other_file_job_running`] first.

use crate::app::Frame;
use crate::ui::draw::TextOptions;
use crate::ui::widgets::{ButtonOptions, ButtonVariant};

const TRAY_WIDTH: f32 = 340.0;
const TRAY_HEIGHT: f32 = 88.0;
const MARGIN: f32 = 16.0;
const SLOT_GAP: f32 = 8.0;

/// Where a tray sits: slots stack upward from the bottom right corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraySlot {
    ShrinkCardArt,
    ConvertToWebp,
    AddSet,
    SuggestTitles,
    SuggestExtraData,
    ImportImages,
}

/// What the Cancel button offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelButton {
    Available,
    /// Already asked to stop: shown greyed while the work winds down.
    Stopping,
    /// The work can't be cancelled.
    Hidden,
}

pub struct TrayEntry<'a> {
    pub title: &'a str,
    /// For example "12 of 40 images".
    pub status: &'a str,
    /// `None` shows a bar that doesn't fill (the amount of work isn't known).
    pub fraction: Option<f32>,
    pub cancel: CancelButton,
}

/// Draws the tray in its slot above everything else; true when Cancel was clicked.
pub fn show_tray(frame: &mut Frame, slot: TraySlot, entry: &TrayEntry) -> bool {
    let palette = frame.palette();
    let (screen_width, screen_height) = frame.ui.screen_size();
    let x = screen_width - TRAY_WIDTH - MARGIN;
    let y = screen_height - MARGIN - TRAY_HEIGHT - slot as usize as f32 * (TRAY_HEIGHT + SLOT_GAP);
    let id = format!("tray:{}", slot as usize);
    frame.overlay(|frame| {
        frame.ui.cover(x, y, TRAY_WIDTH, TRAY_HEIGHT);
        frame.card(x, y, TRAY_WIDTH, TRAY_HEIGHT, Some(12.0), Some(palette.surface_container_high), true);

        let mut cancelled = false;
        let mut title_width = TRAY_WIDTH - 2.0 * 16.0;
        if entry.cancel != CancelButton::Hidden {
            let cancel_id = format!("{id}:cancel");
            let options = ButtonOptions {
                variant: ButtonVariant::Text,
                disabled: entry.cancel == CancelButton::Stopping,
                id: Some(&cancel_id),
                ..ButtonOptions::default()
            };
            let button_width = frame.button_width("Cancel", &options);
            cancelled = frame.button(
                "Cancel",
                x + TRAY_WIDTH - button_width - 8.0,
                y + 6.0,
                Some(button_width),
                None,
                &options,
            );
            title_width -= button_width;
        }
        let title_options = TextOptions::new().width(title_width).middle_of(40.0).medium().ellipsis();
        frame.text(entry.title, x + 16.0, y + 4.0, title_options);
        let status = if entry.cancel == CancelButton::Stopping { "Stopping..." } else { entry.status };
        let status_options = TextOptions::new().width(TRAY_WIDTH - 32.0).size(12.0).color(palette.on_surface_variant);
        frame.text(status, x + 16.0, y + 44.0, status_options);
        frame.progress_bar(x + 16.0, y + 68.0, TRAY_WIDTH - 32.0, 4.0, entry.fraction, None);
        cancelled
    })
}

/// "12 of 40 images" for a job with a count; the bar fills as `done` approaches `total`.
pub fn counted_entry<'a>(
    title: &'a str,
    status: &'a str,
    done: usize,
    total: usize,
    cancel: CancelButton,
) -> TrayEntry<'a> {
    let fraction = if total == 0 { None } else { Some(done as f32 / total as f32) };
    TrayEntry { title, status, fraction, cancel }
}

/// Which parts of the editor are changing files in the game folder.
#[derive(Debug, Default)]
struct FileJobs {
    running: Vec<&'static str>,
}

const FILE_JOBS_ID: &str = "gde:filejobs";

/// Records that `owner` is (or is no longer) changing files. Call it every frame.
pub fn mark_file_job(frame: &mut Frame, owner: &'static str, running: bool) {
    let jobs = frame.ui.state::<FileJobs>(FILE_JOBS_ID);
    jobs.running.retain(|name| *name != owner);
    if running {
        jobs.running.push(owner);
    }
}

/// Whether something other than `owner` is changing files right now.
pub fn other_file_job_running(frame: &mut Frame, owner: &'static str) -> bool {
    frame.ui.state::<FileJobs>(FILE_JOBS_ID).running.iter().any(|name| *name != owner)
}

/// The note shown when a file-changing job is refused because another is running.
pub fn refuse_overlapping_file_job(frame: &mut Frame) {
    frame.ui.toast("Wait for the current job to finish first; both change the game's image files.", None);
}
