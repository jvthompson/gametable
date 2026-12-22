//! Downloads card images for the importer: one image per [`DownloadItem`], saved into the card's set folder.
//! The wizard runs these on background threads through `CardArtJob`; everything here is blocking and
//! knows nothing about the screen.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use gametable_core::import::ImageJob;

use crate::data::file_system::join_path;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
/// Bigger than any card image should be; stops a wrong address from filling the disk.
const MAX_IMAGE_BYTES: u64 = 40 * 1024 * 1024;
const USER_AGENT: &str = concat!("GameTable importer/", env!("CARGO_PKG_VERSION"));

/// One image to fetch and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadItem {
    pub url: String,
    pub destination: PathBuf,
}

/// What happened to one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadOutcome {
    Downloaded {
        bytes: u64,
    },
    /// The file was already in the folder, so nothing was fetched (this is how a stopped run resumes).
    AlreadyThere,
    Failed(String),
}

/// The files to fetch for `jobs` inside `game_folder`: `<game folder>/<set id>/<file name>`.
pub fn items_for_jobs(game_folder: &str, jobs: &[ImageJob]) -> Vec<DownloadItem> {
    jobs.iter()
        .map(|job| DownloadItem {
            url: job.url.clone(),
            destination: PathBuf::from(join_path(&[game_folder, &job.set_id, &job.file_name])),
        })
        .collect()
}

/// How many of `items` still need fetching (their file is not there yet), and how many are already present.
pub fn count_missing(items: &[DownloadItem]) -> (usize, usize) {
    let missing = items.iter().filter(|item| !item.destination.is_file()).count();
    (missing, items.len() - missing)
}

/// Fetches one image with the standard timeouts (the work function for `CardArtJob`).
pub fn fetch_image(item: &DownloadItem) -> DownloadOutcome {
    fetch_image_with_timeouts(item, CONNECT_TIMEOUT, RESPONSE_TIMEOUT)
}

/// Fetches one image: skipped if the file exists, one retry after a failure that could be passing, and the
/// file is written under a temporary name and renamed so a stopped run never leaves half an image behind.
pub fn fetch_image_with_timeouts(
    item: &DownloadItem,
    connect_timeout: Duration,
    response_timeout: Duration,
) -> DownloadOutcome {
    if item.destination.is_file() {
        return DownloadOutcome::AlreadyThere;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(connect_timeout))
        .timeout_recv_response(Some(response_timeout))
        .timeout_recv_body(Some(response_timeout * 4))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut last_error = String::new();
    for attempt in 0..2 {
        match fetch_once(&agent, item) {
            Ok(bytes) => return DownloadOutcome::Downloaded { bytes },
            Err(failure) => {
                let worth_retrying = !failure.permanent;
                last_error = failure.message;
                if !worth_retrying || attempt == 1 {
                    break;
                }
            }
        }
    }
    DownloadOutcome::Failed(last_error)
}

struct Failure {
    message: String,
    /// A missing file or a wrong kind of file will not get better by asking again.
    permanent: bool,
}

fn fetch_once(agent: &ureq::Agent, item: &DownloadItem) -> Result<u64, Failure> {
    let transient = |message: String| Failure { message, permanent: false };
    let mut response = agent.get(&item.url).call().map_err(|error| match error {
        ureq::Error::StatusCode(status) => {
            Failure { message: format!("HTTP {status}"), permanent: (400..500).contains(&status) && status != 429 }
        }
        other => transient(other.to_string()),
    })?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_IMAGE_BYTES)
        .read_to_vec()
        .map_err(|error| transient(format!("download interrupted: {error}")))?;
    if !looks_like_an_image(&bytes) {
        return Err(Failure { message: "the address did not return an image".to_string(), permanent: true });
    }
    write_atomically(item, &bytes)
        .map_err(|error| Failure { message: format!("could not save: {error}"), permanent: true })?;
    Ok(bytes.len() as u64)
}

fn write_atomically(item: &DownloadItem, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = item.destination.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut partial = item.destination.clone().into_os_string();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let result = std::fs::File::create(&partial)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| std::fs::rename(&partial, &item.destination));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

/// PNG, JPEG, WebP or GIF by their opening bytes.
fn looks_like_an_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3, 4];

    /// A tiny local web server: `/ok.png` (an image), `/page` (HTML), `/missing` (404), `/slow` (never answers
    /// in time), `/flaky.png` (a 503 the first time, an image after). Returns its address and how many requests it got.
    fn serve() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = requests.clone();
        std::thread::spawn(move || {
            let flaky_calls = AtomicUsize::new(0);
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                counted.fetch_add(1, Ordering::SeqCst);
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                reader.read_line(&mut request_line).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let path = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body): (&str, Vec<u8>) = match path.as_str() {
                    "/ok.png" => ("200 OK", PNG.to_vec()),
                    "/page" => ("200 OK", b"<html>not an image</html>".to_vec()),
                    "/flaky.png" if flaky_calls.fetch_add(1, Ordering::SeqCst) == 0 => {
                        ("503 Service Unavailable", Vec::new())
                    }
                    "/flaky.png" => ("200 OK", PNG.to_vec()),
                    "/slow" => {
                        std::thread::sleep(Duration::from_millis(1500));
                        ("200 OK", PNG.to_vec())
                    }
                    _ => ("404 Not Found", Vec::new()),
                };
                let header =
                    format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (address, requests)
    }

    fn item(address: &str, path: &str, folder: &std::path::Path) -> DownloadItem {
        DownloadItem {
            url: format!("{address}{path}"),
            destination: folder.join("set").join(format!("{}.png", path.trim_start_matches('/').replace('.', "_"))),
        }
    }

    fn fetch(item: &DownloadItem) -> DownloadOutcome {
        fetch_image_with_timeouts(item, Duration::from_secs(2), Duration::from_millis(400))
    }

    #[test]
    fn images_are_saved_into_the_set_folder_and_a_second_run_skips_them() {
        let folder = std::env::temp_dir().join(format!("gametable_download_ok_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (address, requests) = serve();
        let wanted = item(&address, "/ok.png", &folder);
        assert_eq!(fetch(&wanted), DownloadOutcome::Downloaded { bytes: PNG.len() as u64 });
        assert_eq!(std::fs::read(&wanted.destination).unwrap(), PNG);
        assert!(!wanted.destination.with_extension("png.part").exists());
        let requests_so_far = requests.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(fetch(&wanted), DownloadOutcome::AlreadyThere);
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), requests_so_far, "nothing was fetched again");
        assert_eq!(count_missing(std::slice::from_ref(&wanted)), (0, 1));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_missing_page_a_non_image_and_a_slow_server_fail_without_leaving_files() {
        let folder = std::env::temp_dir().join(format!("gametable_download_fail_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (address, requests) = serve();

        let missing = item(&address, "/missing", &folder);
        assert_eq!(fetch(&missing), DownloadOutcome::Failed("HTTP 404".to_string()));
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 1, "a 404 is not retried");

        let page = item(&address, "/page", &folder);
        assert!(
            matches!(fetch(&page), DownloadOutcome::Failed(message) if message.contains("did not return an image"))
        );

        let slow = item(&address, "/slow", &folder);
        assert!(matches!(fetch(&slow), DownloadOutcome::Failed(_)));
        for failed in [&missing, &page, &slow] {
            assert!(!failed.destination.exists());
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_temporary_server_error_is_retried_once() {
        let folder = std::env::temp_dir().join(format!("gametable_download_retry_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let (address, requests) = serve();
        let flaky = item(&address, "/flaky.png", &folder);
        assert_eq!(fetch(&flaky), DownloadOutcome::Downloaded { bytes: PNG.len() as u64 });
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn jobs_become_files_in_their_set_folders() {
        let jobs = [ImageJob {
            card_id: "1".into(),
            set_id: "core".into(),
            file_name: "01001.png".into(),
            url: "https://x/1.png".into(),
        }];
        let items = items_for_jobs("games/arkham", &jobs);
        assert_eq!(items[0].destination, PathBuf::from("games/arkham/core/01001.png"));
        assert_eq!(count_missing(&items), (1, 0));
    }
}
