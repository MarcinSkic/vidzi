//! The small pictures next to scrobbles in the lists of the window. The window asks the protocol
//! `thumb` (in `lib.rs`) for the picture of a scrobble and gives only its id, so it can reach neither
//! a file nor an address of its choice.
//!
//! Only this file knows where the pictures come from. A new source is a new [`ImageSource`], or just
//! another address in [`sources`].

use std::path::PathBuf;

use tauri::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use tauri::http::{HeaderMap, HeaderValue, Request, Response, StatusCode};
use tauri::{AppHandle, Manager};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::db::discord::{DiscordFile, DiscordFolder};
use crate::db::scrobbles::{self, ThumbnailRow};
use crate::db::with_db;
use crate::discord::presence::{find_file, folder_of_file};
use crate::discord::state::DiscordState;
use crate::error::AppError;
use crate::image_cache::{Answer, Image, ImageCache};
use crate::media_source::SourceKind;
use crate::settings::{SettingsState, ThumbnailSource};
use crate::windows_thumbnails::WindowsThumbnails;

/// Name of the protocol. On Windows the address is `http://thumb.localhost/<id of the scrobble>`.
pub const PROTOCOL: &str = "thumb";

/// How many scrobbles are looked up at once. They share one connection, so each of the others would
/// only keep a thread waiting for it.
const MAX_LOOKUPS: usize = 2;

/// Where a picture can come from.
#[derive(Debug, PartialEq)]
enum ImageSource {
    /// An address, whoever it belongs to.
    Remote(String),
    /// The thumbnail that Windows makes of this file.
    WindowsThumbnail(PathBuf),
}

/// Managed as Tauri state.
pub struct Thumbnails {
    images: ImageCache,
    windows: WindowsThumbnails,
    lookups: Semaphore,
}

impl Thumbnails {
    pub fn start(images_dir: PathBuf) -> Result<Self, AppError> {
        Ok(Self {
            images: ImageCache::new(images_dir)?,
            windows: WindowsThumbnails::start(),
            lookups: Semaphore::new(MAX_LOOKUPS),
        })
    }

    /// The first source that has a picture. The next one is asked only when there is none for good: in
    /// place of a cover still to be downloaded the window would keep the thumbnail of Windows. Without
    /// any picture it asks again later. With the thumbnail of Windows first, one that takes too long
    /// counts as none, so the cover takes its place until the picture is loaded again.
    async fn load(&self, sources: Vec<ImageSource>) -> Option<Image> {
        for source in sources {
            let image = match source {
                ImageSource::Remote(url) => match self.images.get(&url).await {
                    Answer::Found(image) => Some(image),
                    Answer::Failed => None,
                    Answer::NotYet => return None,
                },
                ImageSource::WindowsThumbnail(path) => {
                    self.windows.get(path).await.map(|bytes| Image {
                        bytes,
                        content_type: "image/bmp",
                    })
                }
            };
            if image.is_some() {
                return image;
            }
        }
        None
    }
}

/// Answers a request of the window. Everything that goes wrong is a 404: then there is no picture.
pub async fn respond(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let image = match scrobble_id(request.uri().path()) {
        Some(id) => find_image(app, id).await,
        None => None,
    };
    to_response(image, request.headers())
}

async fn find_image(app: &AppHandle, id: String) -> Option<Image> {
    let thumbnails = app.state::<Thumbnails>();
    let row = {
        // Given back at the end of this block, so it is not held while the picture is loaded.
        // `acquire` fails only for a closed semaphore, and nobody closes it.
        let _permit = thumbnails.lookups.acquire().await.ok()?;
        // The connection, too, is taken only for this one query.
        with_db(app, move |conn| scrobbles::thumbnail_row(conn, &id)).await
    };
    let row = row
        .inspect_err(|error| log::warn!("Cannot look up a thumbnail: {error}"))
        .ok()??;
    let config = app.state::<DiscordState>().snapshot();
    let preferred = app.state::<SettingsState>().thumbnail_source();
    thumbnails
        .load(sources(&row, &config.folders, &config.files, preferred))
        .await
}

/// From the path of the address. The shape is checked only to skip the database for anything else.
fn scrobble_id(path: &str) -> Option<String> {
    let id = path.strip_prefix('/')?;
    Uuid::try_parse(id).ok()?;
    Some(id.to_string())
}

/// Where to look for the picture of a scrobble, the best place first. Nowhere for a scrobble that is
/// not of a file in a folder (#24). `preferred` is the choice in the settings; the folder that decides
/// about the entry of the file can have its own.
fn sources(
    row: &ThumbnailRow,
    folders: &[DiscordFolder],
    files: &[DiscordFile],
    preferred: ThumbnailSource,
) -> Vec<ImageSource> {
    let location = match &row.location {
        Some(location) if row.source == Some(SourceKind::File) => location,
        _ => return Vec::new(),
    };
    if folder_of_file(location).is_none() {
        return Vec::new();
    }
    let listed = find_file(location, folders, files);
    let preferred = listed
        .as_ref()
        .and_then(|file| file.thumbnail_source())
        .unwrap_or(preferred);
    // The entry that the file has now goes before the one saved with the scrobble, which the user may
    // have corrected since. It decides also without a cover: the old one could be of another anime.
    let current = listed.and_then(|file| file.into_anilist());
    let cover_url = match current {
        Some(entry) => entry.cover_url,
        None => row.saved_cover_url.clone(),
    };
    let mut sources = Vec::new();
    if let Some(url) = cover_url {
        sources.push(ImageSource::Remote(url));
    }
    // The shell of Windows does not know `/` in a path.
    let path = PathBuf::from(location.replace('/', "\\"));
    let of_file = ImageSource::WindowsThumbnail(path);
    match preferred {
        ThumbnailSource::Cover => sources.push(of_file),
        ThumbnailSource::File => sources.insert(0, of_file),
    }
    sources
}

/// Another AniList entry or another choice of pictures changes the one of the same scrobble, so a
/// kept one may be used only after asking here (`no-cache`). `ETag` stands for the content: when the window already has the same one,
/// it gets a 304 without the bytes. This is not enough for a picture that is on the page already, which
/// WebView2 does not load again: `stores/thumbnails.ts` makes it do so by changing `?v=` in the address.
fn to_response(image: Option<Image>, request_headers: &HeaderMap) -> Response<Vec<u8>> {
    let mut response = Response::new(Vec::new());
    let Some(image) = image else {
        *response.status_mut() = StatusCode::NOT_FOUND;
        // The file or the entry may be there next time.
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return response;
    };
    let etag = format!("\"{}\"", Uuid::new_v5(&Uuid::NAMESPACE_OID, &image.bytes));
    // The header can have several tags, so this looks for ours among them.
    let is_known = request_headers
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|tags| tags.contains(&etag));

    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    // Always right: a UUID in quotes has only plain letters.
    if let Ok(value) = HeaderValue::from_str(&etag) {
        headers.insert(ETAG, value);
    }
    if is_known {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
    } else {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(image.content_type));
        *response.body_mut() = image.bytes;
    }
    response
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::anilist::AnilistEntry;

    const PATH: &str = r"F:\Anime\Show\a.mkv";

    fn entry(id: i64, cover_url: Option<&str>) -> AnilistEntry {
        AnilistEntry {
            id,
            title: "Title".to_string(),
            cover_url: cover_url.map(str::to_string),
        }
    }

    fn folder(anilist: Option<AnilistEntry>) -> DiscordFolder {
        DiscordFolder {
            path: r"F:\Anime".to_string(),
            anilist,
            name_regex: String::new(),
            line1: "{{ file }}".to_string(),
            line2: String::new(),
            thumbnail_source: None,
        }
    }

    fn own(anilist: AnilistEntry) -> DiscordFile {
        DiscordFile {
            path: PATH.to_lowercase(),
            anilist,
        }
    }

    fn row(
        source: Option<SourceKind>,
        location: Option<&str>,
        cover: Option<&str>,
    ) -> ThumbnailRow {
        ThumbnailRow {
            source,
            location: location.map(str::to_string),
            saved_cover_url: cover.map(str::to_string),
        }
    }

    fn remote(url: &str) -> ImageSource {
        ImageSource::Remote(url.to_string())
    }

    fn windows(path: &str) -> ImageSource {
        ImageSource::WindowsThumbnail(PathBuf::from(path))
    }

    #[test]
    fn cover_goes_before_the_thumbnail_and_the_current_entry_before_the_saved_one() {
        let saved = row(Some(SourceKind::File), Some(PATH), Some("saved"));
        let plain = row(Some(SourceKind::File), Some(PATH), None);
        let of_folder = || folder(Some(entry(1, Some("folder"))));
        let of_file = || own(entry(2, Some("file")));
        // (scrobble, folders, files, the expected cover)
        let cases = [
            (&saved, vec![of_folder()], vec![of_file()], Some("file")),
            (&saved, vec![of_folder()], vec![], Some("folder")),
            (&saved, vec![folder(None)], vec![], Some("saved")),
            (&saved, vec![], vec![], Some("saved")),
            // outside the folders on the list the entry of the file does not count
            (&saved, vec![], vec![of_file()], Some("saved")),
            (&plain, vec![folder(None)], vec![], None),
            (&plain, vec![], vec![], None),
            // the current entry has no cover: an older one would be of another anime
            (&saved, vec![folder(Some(entry(1, None)))], vec![], None),
            (&saved, vec![of_folder()], vec![own(entry(2, None))], None),
        ];
        for (index, (row, folders, files, cover)) in cases.into_iter().enumerate() {
            let mut expected: Vec<ImageSource> = cover.map(remote).into_iter().collect();
            expected.push(windows(PATH));
            let found = sources(row, &folders, &files, ThumbnailSource::Cover);
            assert_eq!(found, expected, "case {index}");
        }
    }

    #[test]
    fn folder_decides_about_the_order_and_otherwise_the_settings() {
        use ThumbnailSource::{Cover, File};
        let row = row(Some(SourceKind::File), Some(PATH), Some("cover"));
        let choosing = |path: &str, choice: Option<ThumbnailSource>| DiscordFolder {
            path: path.to_string(),
            thumbnail_source: choice,
            ..folder(None)
        };
        let outer = |choice| choosing(r"F:\Anime", choice);
        let inner = |choice| choosing(r"F:\Anime\Show", choice);
        // (settings, folders, expected to be first)
        let cases = [
            (Cover, vec![], Cover),
            // a file outside the folders on the list
            (File, vec![], File),
            (File, vec![choosing(r"F:\Films", Some(Cover))], File),
            (File, vec![outer(None)], File),
            (File, vec![outer(Some(Cover))], Cover),
            (Cover, vec![outer(Some(File))], File),
            // the deepest folder decides, also when it leaves the choice to the settings
            (Cover, vec![outer(Some(Cover)), inner(Some(File))], File),
            (Cover, vec![outer(Some(File)), inner(None)], Cover),
        ];
        for (index, (settings, folders, first)) in cases.into_iter().enumerate() {
            let expected = match first {
                Cover => [remote("cover"), windows(PATH)],
                File => [windows(PATH), remote("cover")],
            };
            assert_eq!(
                sources(&row, &folders, &[], settings),
                expected,
                "case {index}"
            );
        }

        // a file with its own entry still goes by its folder
        let files = [own(entry(1, Some("own")))];
        assert_eq!(
            sources(&row, &[outer(Some(File))], &files, Cover),
            [windows(PATH), remote("own")]
        );
    }

    #[test]
    fn scrobble_without_a_folder_has_no_picture_even_with_an_entry() {
        let file = Some(SourceKind::File);
        for (source, location) in [
            (file, None),
            (file, Some("file:///home/user/a.mkv")),
            (file, Some(r"F:\Anime\")),
            (file, Some("a.mkv")),
            (Some(SourceKind::Stream), Some("https://example.com/a.mkv")),
            (Some(SourceKind::Disc), Some("dvd:///H:/#1")),
            (None, Some(PATH)),
            (None, None),
        ] {
            let row = row(source, location, Some("saved"));
            let folders = [folder(Some(entry(1, Some("folder"))))];
            assert_eq!(
                sources(&row, &folders, &[], ThumbnailSource::File),
                [],
                "{source:?} {location:?}"
            );
        }
    }

    #[tokio::test]
    async fn windows_replaces_a_failed_cover_but_not_one_still_to_come() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, "a").unwrap();
        let thumbnails = Thumbnails {
            images: ImageCache::new(dir.path().join("images")).unwrap(),
            windows: WindowsThumbnails::start_with(|| Some(|_: &Path| Some(b"BM".to_vec()))),
            lookups: Semaphore::new(MAX_LOOKUPS),
        };
        // Not HTTPS, so it fails without asking any server.
        let sources = |name: &str| {
            vec![
                remote(&format!("http://127.0.0.1/{name}")),
                ImageSource::WindowsThumbnail(path.clone()),
            ]
        };
        let image = thumbnails.load(sources("a")).await.unwrap();
        assert_eq!(image.content_type, "image/bmp");

        let other_download = thumbnails.images.hold_downloads().await;
        // Skips the waiting for the other download.
        tokio::time::pause();
        assert_eq!(thumbnails.load(sources("b")).await, None);
        tokio::time::resume();
        drop(other_download);
        assert!(thumbnails.load(sources("b")).await.is_some());
    }

    #[tokio::test]
    async fn cover_replaces_a_missing_thumbnail_only_when_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, "a").unwrap();
        let start = |has_thumbnail: bool| Thumbnails {
            images: ImageCache::new(dir.path().join("images")).unwrap(),
            windows: WindowsThumbnails::start_with(move || {
                Some(move |_: &Path| has_thumbnail.then(|| b"BM".to_vec()))
            }),
            lookups: Semaphore::new(MAX_LOOKUPS),
        };
        let sources = || {
            vec![
                ImageSource::WindowsThumbnail(path.clone()),
                remote("http://127.0.0.1/a"),
            ]
        };
        // the cover still to come is not waited for when the file has its picture
        let with_thumbnail = start(true);
        let _other_download = with_thumbnail.images.hold_downloads().await;
        assert!(with_thumbnail.load(sources()).await.is_some());

        let without_thumbnail = start(false);
        let other_download = without_thumbnail.images.hold_downloads().await;
        tokio::time::pause();
        assert_eq!(without_thumbnail.load(sources()).await, None);
        tokio::time::resume();
        drop(other_download);
        assert_eq!(without_thumbnail.load(sources()).await, None);
    }

    #[test]
    fn path_for_windows_has_backslashes() {
        let row = row(Some(SourceKind::File), Some("//nas/share/a.mkv"), None);
        assert_eq!(
            sources(&row, &[], &[], ThumbnailSource::Cover),
            [windows(r"\\nas\share\a.mkv")]
        );
    }

    #[test]
    fn only_an_id_is_accepted() {
        // Uppercase: converted from the old version.
        for id in [
            "3f2b8c1e-5d4a-4b6f-9c7e-1a2b3c4d5e6f",
            "3F2B8C1E-5D4A-0B6F-1C7E-1A2B3C4D5E6F",
        ] {
            assert_eq!(scrobble_id(&format!("/{id}")).as_deref(), Some(id));
        }
        for path in [
            "",
            "/",
            "/a",
            "/https://example.com/a.jpg",
            "/F:/a.mkv",
            "/3f2b8c1e-5d4a-4b6f-9c7e-1a2b3c4d5e6f/a",
        ] {
            assert_eq!(scrobble_id(path), None, "{path}");
        }
    }

    #[test]
    fn response_is_checked_again_every_time() {
        let image = |bytes: &[u8]| {
            Some(Image {
                bytes: bytes.to_vec(),
                content_type: "image/png",
            })
        };
        let first = to_response(image(b"a"), &HeaderMap::new());
        assert_eq!(first.status(), StatusCode::OK);
        assert_eq!(first.headers()[CACHE_CONTROL], "no-cache");
        assert_eq!(first.headers()[CONTENT_TYPE], "image/png");
        assert_eq!(first.body(), b"a");

        let mut known = HeaderMap::new();
        known.insert(IF_NONE_MATCH, first.headers()[ETAG].clone());
        let same = to_response(image(b"a"), &known);
        assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(same.headers()[ETAG], first.headers()[ETAG]);
        assert!(same.body().is_empty());
        let other = to_response(image(b"b"), &known);
        assert_eq!(other.status(), StatusCode::OK);
        assert_eq!(other.body(), b"b");

        let missing = to_response(None, &known);
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(missing.headers()[CACHE_CONTROL], "no-store");
        assert!(missing.body().is_empty());
    }
}
