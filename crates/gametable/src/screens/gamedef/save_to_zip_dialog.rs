//! The editor toolbar's "Save to Zip" (a GameTable addition): packs the game folder into
//! `<folder name>.gamedef` in the game library (see [`crate::data::game_package`]). Asks before
//! replacing an earlier package, shows progress with Cancel, then says where the file went.

use std::path::Path;

use crate::app::Frame;
use crate::data::file_system::base_name;
use crate::data::game_package::{GamePackageJob, PackageError, game_package_path};
use crate::ui::draw::TextOptions;
use crate::ui::overlays::{ConfirmResponse, DialogAction, DialogResponse, DialogSpec};

enum Stage {
    ConfirmingReplace {
        game_folder_path: String,
        package_path: String,
    },
    Packing(GamePackageJob),
    /// The message, and the package's path when it was written (for Show in folder).
    Finished {
        message: String,
        written_path: Option<String>,
    },
}

pub struct SaveToZipFlow {
    stage: Stage,
    /// Set once the package has been written.
    packed: bool,
}

/// "1.4 MB", or "850 KB" below a megabyte.
fn size_text(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn start_packing(game_folder_path: &str) -> Stage {
    match GamePackageJob::start(game_folder_path) {
        Ok(job) => Stage::Packing(job),
        Err(error) => Stage::Finished { message: format!("Could not save to zip: {error}"), written_path: None },
    }
}

impl SaveToZipFlow {
    /// Starts packing `game_folder_path`, or first asks whether to replace an existing package.
    pub fn open(game_folder_path: &str) -> SaveToZipFlow {
        let package_path = game_package_path(game_folder_path);
        let stage = if Path::new(&package_path).exists() {
            Stage::ConfirmingReplace { game_folder_path: game_folder_path.to_string(), package_path }
        } else {
            start_packing(game_folder_path)
        };
        SaveToZipFlow { stage, packed: false }
    }

    /// Draws the current step; false once the flow is over.
    pub fn show(&mut self, frame: &mut Frame) -> bool {
        match &mut self.stage {
            Stage::ConfirmingReplace { game_folder_path, package_path } => {
                let message = format!("{} already exists. Replace it?", base_name(package_path));
                match frame.confirm_dialog("savetozipreplace", "Save to Zip", &message, "Replace", false) {
                    ConfirmResponse::Open => {}
                    ConfirmResponse::Cancelled => return false,
                    ConfirmResponse::Confirmed => self.stage = start_packing(game_folder_path),
                }
                true
            }
            Stage::Packing(job) => {
                if let Some(result) = job.poll() {
                    let file_name = base_name(&job.package_path).to_string();
                    match result {
                        Ok(summary) => {
                            let plural = if summary.file_count == 1 { "" } else { "s" };
                            self.packed = true;
                            self.stage = Stage::Finished {
                                message: format!(
                                    "Saved {file_name} ({} file{plural}, {}) to:\n{}",
                                    summary.file_count,
                                    size_text(summary.package_bytes),
                                    job.package_path
                                ),
                                written_path: Some(job.package_path.clone()),
                            };
                        }
                        Err(PackageError::Cancelled) => {
                            frame.ui.toast(&format!("Save to Zip was cancelled; {file_name} was not written."), None);
                            return false;
                        }
                        Err(PackageError::Failed(error)) => {
                            self.stage = Stage::Finished {
                                message: format!("Could not save {file_name}: {error}"),
                                written_path: None,
                            };
                        }
                    }
                    return true;
                }
                Self::show_progress(frame, job);
                true
            }
            Stage::Finished { message, written_path } => Self::show_finished(frame, message, written_path.as_deref()),
        }
    }

    /// Whether the package was written (once the flow is over).
    pub fn packed(&self) -> bool {
        self.packed
    }

    /// The result, with buttons to find the file when there is one. False once dismissed.
    fn show_finished(frame: &mut Frame, message: &str, written_path: Option<&str>) -> bool {
        let actions = match written_path {
            Some(_) => {
                vec![DialogAction::text("Show in folder"), DialogAction::text("Copy path"), DialogAction::filled("OK")]
            }
            None => vec![DialogAction::filled("OK")],
        };
        let spec = DialogSpec {
            title: Some("Save to Zip"),
            message: Some(message),
            width: 460.0,
            actions: &actions,
            ..DialogSpec::default()
        };
        let response = frame.dialog("savetozipdone", &spec, |_, _, _, _| 0.0);
        match (response, written_path) {
            (DialogResponse::Open, _) => true,
            (DialogResponse::Action(0), Some(path)) if actions.len() == 3 => {
                show_in_folder(path);
                true
            }
            (DialogResponse::Action(1), Some(path)) if actions.len() == 3 => {
                frame.clipboard.set_text(path);
                frame.ui.toast("Path copied.", None);
                true
            }
            _ => false,
        }
    }

    fn show_progress(frame: &mut Frame, job: &GamePackageJob) {
        let (done, total) = (job.files_done(), job.total_files);
        let cancelling = job.is_cancelling();
        let status = if cancelling { "Stopping...".to_string() } else { format!("{done} of {total} files") };
        let title = format!("Saving {}", base_name(&job.package_path));
        let actions = [DialogAction::text("Cancel").disabled(cancelling)];
        let spec = DialogSpec {
            title: Some(&title),
            width: 420.0,
            actions: &actions,
            dismissible: false,
            ..DialogSpec::default()
        };
        let progress = if total == 0 { None } else { Some(done as f32 / total as f32) };
        let response = frame.dialog("savetozipprogress", &spec, |frame, x, y, width| {
            frame.text(&status, x, y, TextOptions::new().width(width));
            frame.progress_bar(x, y + 28.0, width, 4.0, progress, None);
            40.0
        });
        if response == DialogResponse::Action(0) {
            job.cancel();
        }
    }
}

/// Opens the file manager with the file selected where the system supports it, otherwise at its folder.
fn show_in_folder(file_path: &str) {
    let result = if cfg!(target_os = "windows") {
        std::process::Command::new("explorer").arg(format!("/select,{}", file_path.replace('/', "\\"))).spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-R").arg(file_path).spawn()
    } else {
        let folder = Path::new(file_path)
            .parent()
            .map_or_else(|| ".".to_string(), |parent| parent.to_string_lossy().into_owned());
        std::process::Command::new("xdg-open").arg(folder).spawn()
    };
    let _ = result;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_kilobytes_then_megabytes() {
        assert_eq!(size_text(1), "1 KB");
        assert_eq!(size_text(850 * 1024), "850 KB");
        assert_eq!(size_text(1536 * 1024), "1.5 MB");
    }
}
