//! Pictures from the internet, each downloaded once and then read from the disk.
//!
//! It knows nothing about where the addresses come from: whoever needs a picture gives its address
//! and gets the picture. So that no server is flooded, one picture is downloaded at a time, and an
//! address that has failed is not asked again until the app is started again.
//!
//! The addresses never go to the log: they tell what the user watches.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::ACCEPT;
use uuid::Uuid;

use crate::error::AppError;

/// For one whole download.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: usize = 3;
/// A cover has well below 1 MB.
const MAX_SIZE: usize = 5 * 1024 * 1024;

/// How long a request waits for the downloads before it. Then it gives up, so that the requests do
/// not pile up when a server is slow. The address itself has not failed, see [`Answer::NotYet`].
const MAX_WAIT: Duration = Duration::from_secs(20);

const USER_AGENT: &str = concat!("Vidzi/", env!("CARGO_PKG_VERSION"));

/// The bytes of a picture, ready for the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
}

/// What [`ImageCache::get`] has found.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Found(Image),
    /// There is no picture, and the address is not asked again until a restart.
    Failed,
    /// Other downloads took too long. It is worth asking again later.
    NotYet,
}

/// Why there is no picture. The messages go to the log, so there is no address in them.
#[derive(Debug, PartialEq, thiserror::Error)]
enum DownloadError {
    #[error("the address is not HTTPS")]
    NotHttps,
    #[error("the server took too long")]
    TimedOut,
    #[error("no connection, or a wrong redirect")]
    Connection,
    #[error("the server answered {0}")]
    Status(StatusCode),
    #[error("the file is too large")]
    TooLarge,
    #[error("it is not a JPEG, PNG or WebP")]
    NotAnImage,
    #[error("cannot save the file: {0}")]
    Save(std::io::ErrorKind),
}

impl From<reqwest::Error> for DownloadError {
    fn from(error: reqwest::Error) -> Self {
        // Not the error itself: its text may have the address.
        if error.is_timeout() {
            DownloadError::TimedOut
        } else {
            DownloadError::Connection
        }
    }
}

pub struct ImageCache {
    dir: PathBuf,
    http: reqwest::Client,
    /// `false` only in tests, whose server is on this computer and has no certificate.
    https_only: bool,
    /// Held during a download. Tokio's mutex, because it may be held across an `.await`.
    downloading: tokio::sync::Mutex<()>,
    /// The addresses that have failed since the start.
    failed: Mutex<HashSet<String>>,
}

impl ImageCache {
    /// The directory is created with the first picture.
    pub fn new(dir: PathBuf) -> Result<Self, AppError> {
        Self::build(dir, true)
    }

    fn build(dir: PathBuf, https_only: bool) -> Result<Self, AppError> {
        let http = reqwest::Client::builder()
            .timeout(DOWNLOAD_TIMEOUT)
            .user_agent(USER_AGENT)
            // Also for the address that a redirect leads to.
            .https_only(https_only)
            .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
            .build()?;
        Ok(Self {
            dir,
            http,
            https_only,
            downloading: tokio::sync::Mutex::new(()),
            failed: Mutex::new(HashSet::new()),
        })
    }

    /// The picture from the disk, otherwise from the internet.
    pub async fn get(&self, url: &str) -> Answer {
        // Before the line below: what is already here does not wait for any server.
        if let Some(image) = self.read(url).await {
            return Answer::Found(image);
        }
        if self.has_failed(url) {
            return Answer::Failed;
        }
        let Ok(_guard) = tokio::time::timeout(MAX_WAIT, self.downloading.lock()).await else {
            return Answer::NotYet;
        };
        // Asked again, because another request may have got the same picture in the meantime. This is
        // how many rows with one cover make one download.
        if let Some(image) = self.read(url).await {
            return Answer::Found(image);
        }
        if self.has_failed(url) {
            return Answer::Failed;
        }
        match self.download_and_save(url).await {
            Ok(image) => Answer::Found(image),
            Err(error) => {
                log::warn!("Cannot download an image: {error}");
                self.failed().insert(url.to_string());
                Answer::Failed
            }
        }
    }

    /// Stops all downloads until the result is dropped.
    #[cfg(test)]
    pub async fn hold_downloads(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.downloading.lock().await
    }

    async fn download_and_save(&self, url: &str) -> Result<Image, DownloadError> {
        let image = self.download(url).await?;
        let path = self.path_of(url);
        // The closure runs on another thread, so it takes the picture and gives it back.
        let saved = tauri::async_runtime::spawn_blocking(move || {
            save(&path, &image.bytes)?;
            Ok::<Image, std::io::Error>(image)
        })
        .await;
        match saved {
            Ok(Ok(image)) => Ok(image),
            // An error as well: without the file the next row would download it again.
            Ok(Err(error)) => Err(DownloadError::Save(error.kind())),
            Err(_) => Err(DownloadError::Save(std::io::ErrorKind::Other)),
        }
    }

    async fn download(&self, url: &str) -> Result<Image, DownloadError> {
        if self.https_only && !url.starts_with("https://") {
            return Err(DownloadError::NotHttps);
        }
        let mut response = self
            .http
            .get(url)
            .header(ACCEPT, "image/jpeg, image/png, image/webp")
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(DownloadError::Status(response.status()));
        }
        // Counted while it comes: the length announced by the server may be missing or wrong.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > MAX_SIZE {
                return Err(DownloadError::TooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        recognise(bytes).ok_or(DownloadError::NotAnImage)
    }

    /// `None` also for a damaged file, which the next download replaces.
    async fn read(&self, url: &str) -> Option<Image> {
        let path = self.path_of(url);
        let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
            .await
            .ok()?
            .ok()?;
        recognise(bytes)
    }

    /// The name is a UUID v5, a hash of the address that is the same after every start.
    fn path_of(&self, url: &str) -> PathBuf {
        let name = Uuid::new_v5(&Uuid::NAMESPACE_URL, url.as_bytes());
        self.dir.join(name.to_string())
    }

    fn has_failed(&self, url: &str) -> bool {
        self.failed().contains(url)
    }

    fn failed(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Under another name first, so that a file with the final name is always whole. Two downloads never
/// run at once, so they cannot meet in the temporary file.
fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        // Every time, because the user may delete the directory to free the space.
        std::fs::create_dir_all(dir)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// By the first bytes, whatever the server calls it. No SVG: it is a document, not just a picture.
fn recognise(bytes: Vec<u8>) -> Option<Image> {
    let content_type = if bytes.starts_with(b"\xFF\xD8\xFF") {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1A\n") {
        "image/png"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return None;
    };
    Some(Image {
        bytes,
        content_type,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1A\nthe rest";

    /// A server on this computer that counts the requests and gives the same answer to each.
    struct Server {
        address: String,
        requests: Arc<AtomicUsize>,
    }

    impl Server {
        fn start(head: &'static str, body: Vec<u8>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(AtomicUsize::new(0));
            let counter = requests.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    counter.fetch_add(1, Ordering::SeqCst);
                    let mut request = [0; 4096];
                    let _ = stream.read(&mut request);
                    // Gives the other requests time to come while this one is being answered.
                    std::thread::sleep(Duration::from_millis(50));
                    // Errors mean that the client has had enough, as with a too large file.
                    let _ = stream.write_all(
                        format!("HTTP/1.1 {head}\r\nConnection: close\r\n\r\n").as_bytes(),
                    );
                    let _ = stream.write_all(&body);
                }
            });
            Self { address, requests }
        }

        fn url(&self, name: &str) -> String {
            format!("{}/{name}", self.address)
        }

        fn requests(&self) -> usize {
            self.requests.load(Ordering::SeqCst)
        }
    }

    fn cache(dir: &Path) -> ImageCache {
        ImageCache::build(dir.join("images"), false).unwrap()
    }

    #[tokio::test]
    async fn second_read_comes_from_the_disk_also_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        // The type comes from the bytes, not from the header.
        let server = Server::start("200 OK\r\nContent-Type: text/html", PNG.to_vec());
        let expected = || {
            Answer::Found(Image {
                bytes: PNG.to_vec(),
                content_type: "image/png",
            })
        };
        let first = cache(dir.path());
        assert_eq!(first.get(&server.url("a")).await, expected());
        assert_eq!(first.get(&server.url("a")).await, expected());
        assert_eq!(cache(dir.path()).get(&server.url("a")).await, expected());
        assert_eq!(server.requests(), 1);
        // another address is another picture
        assert_eq!(first.get(&server.url("b")).await, expected());
        assert_eq!(server.requests(), 2);
        // no temporary files are left
        let files = std::fs::read_dir(dir.path().join("images")).unwrap();
        assert_eq!(files.count(), 2);
    }

    #[tokio::test]
    async fn requests_at_the_same_time_make_one_download() {
        let dir = tempfile::tempdir().unwrap();
        for (head, is_found) in [("200 OK", true), ("404 Not Found", false)] {
            let server = Server::start(head, PNG.to_vec());
            let cache = Arc::new(cache(dir.path()));
            let mut tasks = Vec::new();
            for _ in 0..20 {
                let cache = cache.clone();
                let url = server.url("a");
                tasks.push(tokio::spawn(async move { cache.get(&url).await }));
            }
            for task in tasks {
                let answer = task.await.unwrap();
                assert_eq!(answer != Answer::Failed, is_found, "{head}");
            }
            assert_eq!(server.requests(), 1, "{head}");
        }
    }

    #[tokio::test]
    async fn failure_is_remembered_until_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        for (head, body) in [
            ("404 Not Found", PNG.to_vec()),
            ("500 Internal Server Error", PNG.to_vec()),
            (
                "200 OK",
                b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(),
            ),
            ("200 OK", Vec::new()),
            ("200 OK", [PNG, &vec![0; MAX_SIZE]].concat()),
        ] {
            let server = Server::start(head, body);
            let first = cache(dir.path());
            assert_eq!(first.get(&server.url("a")).await, Answer::Failed, "{head}");
            assert_eq!(first.get(&server.url("a")).await, Answer::Failed, "{head}");
            assert_eq!(server.requests(), 1, "{head}");
            assert_eq!(
                cache(dir.path()).get(&server.url("a")).await,
                Answer::Failed
            );
            assert_eq!(server.requests(), 2, "{head}");
        }
        assert!(!dir.path().join("images").exists(), "nothing was saved");
    }

    /// A paused clock skips the waiting.
    #[tokio::test(start_paused = true)]
    async fn waiting_too_long_is_not_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start("200 OK", PNG.to_vec());
        let cache = cache(dir.path());
        let other_download = cache.hold_downloads().await;
        assert_eq!(cache.get(&server.url("a")).await, Answer::NotYet);
        assert_eq!(server.requests(), 0);
        drop(other_download);
        // The server is real, so the download needs the real time.
        tokio::time::resume();
        let answer = cache.get(&server.url("a")).await;
        assert!(matches!(answer, Answer::Found(_)), "{answer:?}");
        assert_eq!(server.requests(), 1);
    }

    #[tokio::test]
    async fn every_failure_has_its_own_reason() {
        let dir = tempfile::tempdir().unwrap();
        let cache = cache(dir.path());
        let large = Server::start("200 OK", [PNG, &vec![0; MAX_SIZE]].concat());
        let result = cache.download(&large.url("a")).await;
        assert_eq!(result, Err(DownloadError::TooLarge));
        let text = Server::start("200 OK", b"hello".to_vec());
        let result = cache.download(&text.url("a")).await;
        assert_eq!(result, Err(DownloadError::NotAnImage));
        let missing = Server::start("404 Not Found", Vec::new());
        let result = cache.download(&missing.url("a")).await;
        assert_eq!(result, Err(DownloadError::Status(StatusCode::NOT_FOUND)));
        // it leads back to itself
        let circle = Server::start("302 Found\r\nLocation: /a", Vec::new());
        let result = cache.download(&circle.url("a")).await;
        assert_eq!(result, Err(DownloadError::Connection));
        assert_eq!(circle.requests(), MAX_REDIRECTS + 1);
    }

    #[tokio::test]
    async fn only_https_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start("200 OK", PNG.to_vec());
        let cache = ImageCache::new(dir.path().to_path_buf()).unwrap();
        assert_eq!(cache.get(&server.url("a")).await, Answer::Failed);
        // The client refuses it too, and it also checks where a redirect leads.
        assert!(cache.http.get(server.url("a")).send().await.is_err());
        assert_eq!(
            cache.get("file:///C:/Windows/win.ini").await,
            Answer::Failed
        );
        assert_eq!(server.requests(), 0);
    }

    #[tokio::test]
    async fn damaged_file_is_downloaded_again() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start("200 OK", PNG.to_vec());
        let cache = cache(dir.path());
        for damaged in [&b""[..], &[0; 100]] {
            save(&cache.path_of(&server.url("a")), damaged).unwrap();
            let answer = cache.get(&server.url("a")).await;
            assert!(matches!(answer, Answer::Found(image) if image.bytes == PNG));
        }
        assert_eq!(server.requests(), 2);
    }

    #[test]
    fn types_are_recognised_by_the_first_bytes() {
        for (bytes, expected) in [
            (&b"\xFF\xD8\xFF\xE0"[..], Some("image/jpeg")),
            (PNG, Some("image/png")),
            (b"RIFF\x10\0\0\0WEBPVP8 ", Some("image/webp")),
            (b"RIFF\x10\0\0\0WAVEfmt ", None),
            (b"RIFF", None),
            (b"GIF89a", None),
            (b"<?xml version=\"1.0\"?><svg/>", None),
            (b"", None),
        ] {
            let image = recognise(bytes.to_vec());
            assert_eq!(image.map(|image| image.content_type), expected, "{bytes:?}");
        }
    }
}
