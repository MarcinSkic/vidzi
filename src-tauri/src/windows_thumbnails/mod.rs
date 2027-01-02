//! Thumbnails that Windows makes, the same as in Explorer. Windows keeps them in its own cache, so we
//! remember only the files it has failed for.
//!
//! A file on a disconnected network drive can hold a call for a minute, and nothing can stop it. So
//! the calls have a few threads of their own: when all of them hang, there are no thumbnails for a
//! while, but everything else works.

mod shell;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use tokio::sync::oneshot;

use shell::Com;

const THREADS: usize = 4;
/// More than the rows on a screen. When there are more, the oldest request is dropped.
const MAX_WAITING: usize = 200;
/// After this the request gets no thumbnail, even if the call is still running.
const MAX_WAIT: Duration = Duration::from_secs(20);

/// A picture from the top row down, 4 bytes per pixel: blue, green, red, alpha. The colours are
/// already multiplied by the alpha, as Windows keeps them.
#[derive(Debug, Clone, PartialEq)]
struct Pixels {
    width: i32,
    height: i32,
    bytes: Vec<u8>,
}

struct Job {
    path: PathBuf,
    /// Dropping it without an answer tells the one who waits that there will be none.
    reply: oneshot::Sender<Option<Vec<u8>>>,
}

/// How the file looked when its thumbnail failed. A change, e.g. the end of a download, means
/// another try.
type Stamp = (u64, Option<SystemTime>);

#[derive(Default)]
struct Shared {
    waiting: Mutex<VecDeque<Job>>,
    /// Wakes up a thread when something comes to `waiting`.
    added: Condvar,
    failed: Mutex<HashMap<PathBuf, Stamp>>,
}

impl Shared {
    fn waiting(&self) -> MutexGuard<'_, VecDeque<Job>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn failed(&self) -> MutexGuard<'_, HashMap<PathBuf, Stamp>> {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, job: Job) {
        let mut waiting = self.waiting();
        waiting.push_back(job);
        if waiting.len() > MAX_WAITING {
            waiting.pop_front();
        }
        self.added.notify_one();
    }

    /// Sleeps until there is something to do. The newest request goes first: after quick scrolling
    /// its row is the one on the screen.
    fn take(&self) -> Job {
        let mut waiting = self.waiting();
        loop {
            match waiting.pop_back() {
                // Its request has given up after `MAX_WAIT`.
                Some(job) if job.reply.is_closed() => {}
                Some(job) => return job,
                None => {
                    // Gives the lock back while it sleeps.
                    waiting = self
                        .added
                        .wait(waiting)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    /// `None` for a file that is not there, which is not remembered: its drive may come back.
    fn thumbnail(
        &self,
        path: &Path,
        extract: impl Fn(&Path) -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        let metadata = std::fs::metadata(path).ok()?;
        if !metadata.is_file() {
            return None;
        }
        let stamp = (metadata.len(), metadata.modified().ok());
        if self.failed().get(path) == Some(&stamp) {
            return None;
        }
        let image = extract(path);
        if image.is_none() {
            self.failed().insert(path.to_path_buf(), stamp);
        }
        image
    }
}

/// `Clone` copies only the `Arc`.
#[derive(Clone)]
pub struct WindowsThumbnails {
    shared: Arc<Shared>,
}

impl WindowsThumbnails {
    /// Starts the threads. They live as long as the app.
    pub fn start() -> Self {
        // Runs once on each thread, because COM has to be started on every one of them.
        Self::start_with(|| {
            let com = Com::start()
                .inspect_err(|error| {
                    log::warn!("A thread for thumbnails has ended: {}", error.code());
                })
                .ok()?;
            Some(move |path: &Path| {
                let pixels = shell::thumbnail(&com, path)
                    // The code only: the message could have the path.
                    .inspect_err(|error| log::debug!("No Windows thumbnail: {}", error.code()))
                    .ok()?;
                Some(to_bmp(pixels))
            })
        })
    }

    /// `make` is called on every thread and gives the function that makes a thumbnail. Tests put
    /// their own there. `None` ends the thread: it must take no files, or they would count as failed.
    /// With no thread left the requests give up after `MAX_WAIT`, and the queue is limited anyway.
    pub(crate) fn start_with<E>(make: impl Fn() -> Option<E> + Clone + Send + 'static) -> Self
    where
        E: Fn(&Path) -> Option<Vec<u8>>,
    {
        let shared = Arc::new(Shared::default());
        for _ in 0..THREADS {
            let shared = shared.clone();
            let make = make.clone();
            let thread = std::thread::Builder::new().name("thumbnails".to_string());
            let started = thread.spawn(move || {
                let Some(extract) = make() else {
                    return;
                };
                loop {
                    let job = shared.take();
                    let image = shared.thumbnail(&job.path, &extract);
                    // An error = nobody waits any more.
                    let _ = job.reply.send(image);
                }
            });
            if let Err(error) = started {
                log::warn!("Cannot start a thread for thumbnails: {error}");
            }
        }
        Self { shared }
    }

    /// The thumbnail as a BMP file, `None` when there is none or it takes too long.
    pub async fn get(&self, path: PathBuf) -> Option<Vec<u8>> {
        let (reply, answer) = oneshot::channel();
        self.shared.add(Job { path, reply });
        // Three layers: in time, answered at all, and with a thumbnail.
        tokio::time::timeout(MAX_WAIT, answer).await.ok()?.ok()?
    }
}

/// `BITMAPV4HEADER`, the oldest one that says which bytes are the alpha.
const BMP_INFO_SIZE: u32 = 108;
const BMP_HEADER_SIZE: u32 = 14 + BMP_INFO_SIZE;
/// The colours are where the masks say.
const BI_BITFIELDS: u32 = 3;

/// A BMP is a header and the pixels as they are, so no library is needed to write one.
fn to_bmp(mut pixels: Pixels) -> Vec<u8> {
    fix_alpha(&mut pixels.bytes);
    let size = pixels.bytes.len() as u32;
    let mut bmp = Vec::with_capacity(pixels.bytes.len() + BMP_HEADER_SIZE as usize);
    // All numbers are little-endian (`le`).
    bmp.extend(b"BM");
    bmp.extend((BMP_HEADER_SIZE + size).to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(BMP_HEADER_SIZE.to_le_bytes());
    bmp.extend(BMP_INFO_SIZE.to_le_bytes());
    bmp.extend(pixels.width.to_le_bytes());
    // Negative = from the top row down.
    bmp.extend((-pixels.height).to_le_bytes());
    bmp.extend(1u16.to_le_bytes());
    bmp.extend(32u16.to_le_bytes());
    bmp.extend(BI_BITFIELDS.to_le_bytes());
    bmp.extend(size.to_le_bytes());
    // The resolution and the number of colours: nothing to say.
    bmp.extend([0; 16]);
    for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
        bmp.extend(mask.to_le_bytes());
    }
    bmp.extend(b"BGRs");
    // The colour space above is the usual sRGB, so the rest of the header does not matter.
    bmp.resize(BMP_HEADER_SIZE as usize, 0);
    bmp.extend(pixels.bytes);
    bmp
}

/// Browsers want colours that are not multiplied by the alpha. A picture with no alpha at all has
/// zeros there, and would be invisible.
fn fix_alpha(bytes: &mut [u8]) {
    // The whole picture cut into pixels; `_` is an incomplete one at the end, which never happens.
    let (pixels, _) = bytes.as_chunks_mut::<4>();
    let has_alpha = pixels.iter().any(|pixel| pixel[3] != 0);
    for pixel in pixels {
        let alpha = u32::from(pixel[3]);
        if !has_alpha {
            pixel[3] = 255;
        } else if alpha != 0 && alpha != 255 {
            for color in &mut pixel[..3] {
                let full = (u32::from(*color) * 255 + alpha / 2) / alpha;
                *color = full.min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    use super::*;

    fn number(bytes: &[u8], at: usize) -> i32 {
        i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn bmp_has_the_header_and_the_pixels() {
        let bmp = to_bmp(Pixels {
            width: 1,
            height: 2,
            bytes: vec![1, 2, 3, 255, 4, 5, 6, 255],
        });
        assert_eq!(bmp.len(), 122 + 8);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(number(&bmp, 2), 130, "size of the file");
        assert_eq!(number(&bmp, 10), 122, "where the pixels start");
        assert_eq!(number(&bmp, 14), 108, "size of the second header");
        assert_eq!((number(&bmp, 18), number(&bmp, 22)), (1, -2));
        assert_eq!(&bmp[26..30], [1, 0, 32, 0]);
        assert_eq!(number(&bmp, 30), 3);
        assert_eq!(number(&bmp, 34), 8);
        assert_eq!(number(&bmp, 54), 0x00FF_0000, "red");
        assert_eq!(&bmp[70..74], b"BGRs");
        assert_eq!(&bmp[122..], [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn alpha_is_undone_or_filled_in() {
        for (mut bytes, expected) in [
            // none at all = a picture that is not transparent
            (
                vec![1, 2, 3, 0, 4, 5, 6, 0],
                vec![1, 2, 3, 255, 4, 5, 6, 255],
            ),
            // a half-transparent pixel, a clear one, and a full one
            (
                vec![64, 128, 0, 128, 0, 0, 0, 0, 7, 8, 9, 255],
                vec![128, 255, 0, 128, 0, 0, 0, 0, 7, 8, 9, 255],
            ),
            // a wrong one, brighter than its alpha allows
            (vec![200, 0, 0, 100], vec![255, 0, 0, 100]),
        ] {
            fix_alpha(&mut bytes);
            assert_eq!(bytes, expected);
        }
    }

    #[tokio::test]
    async fn failure_is_remembered_until_the_file_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let thumbnails = WindowsThumbnails::start_with(move || {
            let counter = counter.clone();
            Some(move |path: &Path| {
                counter.fetch_add(1, Ordering::SeqCst);
                let bytes = std::fs::read(path).unwrap();
                (bytes == b"whole").then_some(bytes)
            })
        });
        // missing, then a folder: Windows is not even asked
        assert_eq!(thumbnails.get(path.clone()).await, None);
        assert_eq!(thumbnails.get(dir.path().to_path_buf()).await, None);
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        std::fs::write(&path, "part").unwrap();
        assert_eq!(thumbnails.get(path.clone()).await, None);
        assert_eq!(thumbnails.get(path.clone()).await, None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        std::fs::write(&path, "whole").unwrap();
        for _ in 0..2 {
            assert_eq!(
                thumbnails.get(path.clone()).await.as_deref(),
                Some(&b"whole"[..])
            );
        }
        // what works is not remembered: Windows has its own cache
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    /// Time is skipped, so the test does not really wait.
    #[tokio::test(start_paused = true)]
    async fn without_threads_requests_give_up_and_no_file_counts_as_failed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, "a").unwrap();
        let thumbnails = WindowsThumbnails::start_with(|| None::<fn(&Path) -> Option<Vec<u8>>>);
        assert_eq!(thumbnails.get(path.clone()).await, None);
        assert!(thumbnails.shared.failed().is_empty());
        for _ in 0..2 * MAX_WAITING {
            let (reply, _) = oneshot::channel();
            let path = path.clone();
            thumbnails.shared.add(Job { path, reply });
        }
        assert_eq!(thumbnails.shared.waiting().len(), MAX_WAITING);
    }

    /// Every thread hangs until the test lets it go.
    #[tokio::test]
    async fn requests_do_not_pile_up_behind_hanging_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, "a").unwrap();
        let (started, has_started) = mpsc::channel();
        let gate = Arc::new(Mutex::new(()));
        let closed = gate.lock().unwrap();
        let for_threads = gate.clone();
        let thumbnails = WindowsThumbnails::start_with(move || {
            let started = started.clone();
            let gate = for_threads.clone();
            Some(move |_: &Path| {
                started.send(()).unwrap();
                drop(gate.lock().unwrap_or_else(PoisonError::into_inner));
                Some(Vec::new())
            })
        });
        let request = || {
            let (reply, answer) = oneshot::channel();
            let path = path.clone();
            thumbnails.shared.add(Job { path, reply });
            answer
        };
        let mut hanging = Vec::new();
        for _ in 0..THREADS {
            hanging.push(request());
            // One at a time, so that each gets a thread.
            has_started.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let mut oldest = request();
        let mut others: Vec<_> = (0..MAX_WAITING).map(|_| request()).collect();
        assert_eq!(thumbnails.shared.waiting().len(), MAX_WAITING);
        assert!(oldest.try_recv().is_err(), "dropped");
        // No thread for the newest one, but it still waits.
        let newest = others.pop().unwrap();
        // As if they had given up after `MAX_WAIT`.
        others.clear();
        drop(closed);
        assert_eq!(newest.await, Ok(Some(Vec::new())));
        for answer in hanging {
            assert_eq!(answer.await, Ok(Some(Vec::new())));
        }
        // Only the hanging ones and the newest one reached Windows.
        assert_eq!(has_started.try_iter().count(), 1);
    }

    /// The real Windows, with a picture whose top is red and bottom blue.
    #[tokio::test]
    async fn windows_gives_the_thumbnail_of_a_picture_the_right_way_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Żółw.bmp");
        let (width, height) = (400, 200);
        let mut bytes = Vec::new();
        for row in 0..height {
            let pixel = if row < height / 2 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
            for _ in 0..width {
                bytes.extend(pixel);
            }
        }
        let picture = Pixels {
            width,
            height,
            bytes,
        };
        std::fs::write(&path, to_bmp(picture)).unwrap();
        let text = dir.path().join("a.mkv");
        std::fs::write(&text, "not a video").unwrap();

        let thumbnails = WindowsThumbnails::start();
        let bmp = thumbnails.get(path).await.expect("a thumbnail");
        let (width, height) = (number(&bmp, 18), -number(&bmp, 22));
        assert_eq!((width, height), (256, 128));
        let pixel = |x: i32, y: i32| {
            let at = 122 + ((y * width + x) * 4) as usize;
            [bmp[at], bmp[at + 1], bmp[at + 2], bmp[at + 3]]
        };
        for x in [10, 245] {
            assert_eq!(pixel(x, 20), [0, 0, 255, 255], "red at the top");
            assert_eq!(pixel(x, 108), [255, 0, 0, 255], "blue at the bottom");
        }
        // No icon of a program instead.
        assert_eq!(thumbnails.get(text).await, None);
    }
}
