//! Entries of AniList (#35): the number from a link, and one question about the title and the cover.
//!
//! AniList gets only that number, and only when the user clicks "Fetch": never a file name or a
//! path. The log gets only the cause of a failed connection, at the level `debug`: never the link,
//! the number or the title.

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::discord::presence::TEXT_MIN_UTF16;
use crate::error::AppError;
use crate::text::utf16_len;

const API_URL: &str = "https://graphql.anilist.co";

/// For the whole request. The user is looking at the form and waiting.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// AniList has to know which program asks, but nothing about the user.
const USER_AGENT: &str = concat!("Vidzi/", env!("CARGO_PKG_VERSION"));

/// The number goes in as a variable, so the text of the query is always the same.
const QUERY: &str = "query ($id: Int) {
    Media(id: $id, type: ANIME) {
        id
        title { romaji english }
        coverImage { extraLarge large }
    }
}";

/// Discord refuses the whole activity when the address of the picture is longer.
const COVER_URL_MAX: usize = 256;

/// An anime on AniList. The window gets it from `fetch_anilist_entry` and sends it back to be
/// saved, with the title corrected by the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnilistEntry {
    /// The number of the entry on AniList.
    pub id: i64,
    pub title: String,
    pub cover_url: Option<String>,
}

impl AnilistEntry {
    /// Checks what came back from the window and drops the spaces around the title. A title too short
    /// for Discord is refused here and not in `fetch`: there are such anime ("K"), and the user can
    /// correct the title only after it has been fetched.
    pub fn validated(self) -> Result<Self, AppError> {
        let title = self.title.trim().to_string();
        let is_cover_ok = match &self.cover_url {
            Some(url) => is_cover_url(url),
            None => true,
        };
        if self.id <= 0 || utf16_len(&title) < TEXT_MIN_UTF16 || !is_cover_ok {
            return Err(AppError::InvalidAnilistEntry);
        }
        // `..self` takes the other fields over from the old value.
        Ok(Self { title, ..self })
    }
}

/// Asks AniList about the anime under `link`. Writes nothing.
pub async fn fetch(link: &str) -> Result<AnilistEntry, AppError> {
    let id = parse_link(link).ok_or(AppError::InvalidAnilistLink)?;
    // Built for each click: these are rare, so there is no connection worth keeping open.
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(USER_AGENT)
        // The question is for AniList only.
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = client
        .post(API_URL)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json")
        .body(json!({ "query": QUERY, "variables": { "id": id } }).to_string())
        .send()
        .await
        .map_err(unreachable)?;
    let status = response.status();
    let body = response.bytes().await.map_err(unreachable)?;
    parse_answer(id, status, &body)
}

/// The window gets a short message, the log the cause.
fn unreachable(error: reqwest::Error) -> AppError {
    // `{:?}`, because the plain message leaves out the cause, e.g. a timeout or a bad certificate.
    // Nothing of the question is in it: the number was sent in the body, not in the address.
    log::debug!("Cannot reach AniList: {:?}", error.without_url());
    AppError::AnilistUnreachable
}

/// The number from `https://anilist.co/anime/<id>`, whatever follows it, or a number alone.
/// `None` for anything else, also for a manga.
fn parse_link(link: &str) -> Option<i64> {
    let link = link.trim();
    if let Some(id) = parse_id(link) {
        return Some(id);
    }
    let lowercase = link.to_lowercase();
    let has_scheme = lowercase.starts_with("https://") || lowercase.starts_with("http://");
    let url = if has_scheme {
        Url::parse(link)
    } else {
        Url::parse(&format!("https://{link}"))
    };
    let url = url.ok()?;
    // The whole host, because `anilist.co.example.com` is another site. `Url` has already changed
    // it to lower case.
    if !matches!(url.host_str()?, "anilist.co" | "www.anilist.co") {
        return None;
    }
    let mut parts = url.path_segments()?;
    if parts.next()? != "anime" {
        return None;
    }
    parse_id(parts.next()?)
}

fn parse_id(text: &str) -> Option<i64> {
    // `parse` alone would also take "+5".
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // `Int` in GraphQL has 32 bits.
    let id: i32 = text.parse().ok()?;
    (id > 0).then_some(i64::from(id))
}

/// What AniList answered to the question about the entry `id`.
fn parse_answer(id: i64, status: StatusCode, body: &[u8]) -> Result<AnilistEntry, AppError> {
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(AppError::AnilistTooManyRequests);
    }
    let answer: Value =
        serde_json::from_slice(body).map_err(|_| AppError::AnilistUnexpectedAnswer)?;
    // Reading a missing key of a `Value` never panics, it gives `Null`. `get` tells the two apart:
    // a missing entry is `"Media": null`, together with HTTP 404.
    let media = answer["data"]
        .get("Media")
        .ok_or(AppError::AnilistUnexpectedAnswer)?;
    if media.is_null() && (status == StatusCode::NOT_FOUND || status.is_success()) {
        return Err(AppError::AnilistNotFound);
    }
    if !status.is_success() || media["id"].as_i64() != Some(id) {
        return Err(AppError::AnilistUnexpectedAnswer);
    }

    let title = [&media["title"]["english"], &media["title"]["romaji"]]
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|title| !title.is_empty())
        .ok_or(AppError::AnilistUnexpectedAnswer)?;
    // Without a usable cover the entry is still good.
    let cover_url = [
        &media["coverImage"]["extraLarge"],
        &media["coverImage"]["large"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|url| is_cover_url(url));
    Ok(AnilistEntry {
        id,
        title: title.to_string(),
        cover_url: cover_url.map(str::to_string),
    })
}

/// Whether the address may be given to Discord, which downloads the picture from it.
fn is_cover_url(text: &str) -> bool {
    let Ok(url) = Url::parse(text) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    text.starts_with("https://")
        && text.len() <= COVER_URL_MAX
        && (host == "anilist.co" || host.ends_with(".anilist.co"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COVER: &str =
        "https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/nx101633-kRp4u7VmRb5h.jpg";

    #[test]
    fn number_is_found_in_every_form_of_the_link() {
        for link in [
            "https://anilist.co/anime/101633",
            "https://anilist.co/anime/101633/",
            "https://anilist.co/anime/101633/BanG-Dream-2nd-Season/",
            "https://anilist.co/anime/101633/BanG-Dream-2nd-Season/characters",
            "https://anilist.co/anime/101633?from=https://example.com#top",
            "http://www.anilist.co/anime/101633",
            "HTTPS://AniList.co/anime/101633",
            "anilist.co/anime/101633?a=http://b",
            "www.anilist.co/anime/101633",
            "  https://anilist.co/anime/101633\n",
            "101633",
        ] {
            assert_eq!(parse_link(link), Some(101633), "{link}");
        }
    }

    #[test]
    fn other_links_are_refused() {
        for link in [
            "",
            " ",
            "0",
            "-5",
            "+5",
            "2147483648",
            "99999999999999999999",
            "BanG Dream",
            "https://anilist.co/manga/101633",
            "https://anilist.co/anime",
            "https://anilist.co/anime/",
            "https://anilist.co/anime/BanG-Dream",
            "https://anilist.co/user/anime/101633",
            "https://anilist.co/",
            "https://myanimelist.net/anime/101633",
            "https://anilist.co.example.com/anime/101633",
            "https://notanilist.co/anime/101633",
            "https://anilist.co@example.com/anime/101633",
            "https://example.com/https://anilist.co/anime/101633",
            "ftp://anilist.co/anime/101633",
        ] {
            assert_eq!(parse_link(link), None, "{link}");
        }
    }

    /// An answer with the given `title` and `coverImage`.
    fn answer(title: Value, cover: Value) -> Result<AnilistEntry, AppError> {
        let media = json!({ "id": 101633, "title": title, "coverImage": cover });
        let body = json!({ "data": { "Media": media } }).to_string();
        parse_answer(101633, StatusCode::OK, body.as_bytes())
    }

    #[test]
    fn english_title_goes_before_romaji() {
        for (title, expected) in [
            (json!({ "romaji": "R", "english": "E" }), "E"),
            (json!({ "romaji": " R ", "english": null }), "R"),
            (json!({ "romaji": "R", "english": "  " }), "R"),
            (json!({ "romaji": "R" }), "R"),
        ] {
            let entry = answer(title, json!({ "extraLarge": COVER })).unwrap();
            assert_eq!(entry.title, expected);
            assert_eq!(entry.id, 101633);
            assert_eq!(entry.cover_url.as_deref(), Some(COVER));
        }
        let error = answer(json!({ "romaji": "", "english": null }), json!(null)).unwrap_err();
        assert!(matches!(error, AppError::AnilistUnexpectedAnswer));
    }

    /// Too short for Discord, but the user can correct it only when it has been fetched.
    #[test]
    fn title_of_one_letter_can_be_fetched_but_not_saved() {
        let entry = answer(json!({ "english": "K" }), json!(null)).unwrap();
        assert_eq!(entry.title, "K");
        let error = entry.validated().unwrap_err();
        assert!(matches!(error, AppError::InvalidAnilistEntry));
    }

    #[test]
    fn largest_usable_cover_is_taken_or_none() {
        let large = "https://s4.anilist.co/large.jpg";
        for (cover, expected) in [
            (json!({ "extraLarge": COVER, "large": large }), Some(COVER)),
            (json!({ "extraLarge": null, "large": large }), Some(large)),
            (
                json!({ "extraLarge": "http://s4.anilist.co/a.jpg", "large": large }),
                Some(large),
            ),
            (json!({ "extraLarge": "", "large": null }), None),
            (json!(null), None),
        ] {
            let entry = answer(json!({ "english": "E" }), cover).unwrap();
            assert_eq!(entry.cover_url.as_deref(), expected);
        }
    }

    #[test]
    fn every_failure_has_its_own_error() {
        let not_found =
            r#"{"errors":[{"message":"Not Found.","status":404}],"data":{"Media":null}}"#;
        let parse = |status: u16, body: &str| {
            let status = StatusCode::from_u16(status).unwrap();
            parse_answer(1, status, body.as_bytes()).unwrap_err()
        };
        assert!(matches!(parse(404, not_found), AppError::AnilistNotFound));
        for body in ["", not_found] {
            assert!(matches!(parse(429, body), AppError::AnilistTooManyRequests));
        }
        let other_entry = r#"{"data":{"Media":{"id":2,"title":{"english":"E"}}}}"#;
        for (status, body) in [
            (404, "<html>"),
            (500, not_found),
            (200, ""),
            (200, "[]"),
            (200, r#"{"data":null}"#),
            (200, other_entry),
            (302, ""),
        ] {
            assert!(
                matches!(parse(status, body), AppError::AnilistUnexpectedAnswer),
                "{status} {body}"
            );
        }
    }

    #[test]
    fn entry_from_the_window_is_checked() {
        let entry = |id: i64, title: &str, cover_url: Option<&str>| {
            let entry = AnilistEntry {
                id,
                title: title.to_string(),
                cover_url: cover_url.map(str::to_string),
            };
            entry.validated()
        };
        assert_eq!(entry(1, " AB ", Some(COVER)).unwrap().title, "AB");
        assert!(entry(1, "AB", None).is_ok());
        assert!(entry(1, "AB", Some("https://anilist.co/a.jpg")).is_ok());

        // one emoji is two units
        assert!(entry(1, "🎵", None).is_ok());

        let too_long = format!("https://anilist.co/{}", "a".repeat(COVER_URL_MAX));
        for (id, title, cover_url) in [
            (0, "AB", None),
            (-1, "AB", None),
            (1, "", None),
            (1, " \n", None),
            (1, " x ", None),
            (1, "AB", Some("")),
            (1, "AB", Some("http://s4.anilist.co/a.jpg")),
            (1, "AB", Some("https://example.com/a.jpg")),
            (1, "AB", Some("https://notanilist.co/a.jpg")),
            (1, "AB", Some("https://anilist.co.example.com/a.jpg")),
            (1, "AB", Some("https://anilist.co@example.com/a.jpg")),
            (1, "AB", Some(too_long.as_str())),
        ] {
            let error = entry(id, title, cover_url).unwrap_err();
            assert!(
                matches!(error, AppError::InvalidAnilistEntry),
                "{id} {title} {cover_url:?}"
            );
        }
    }

    #[test]
    fn entry_has_the_shape_the_window_expects() {
        let entry = AnilistEntry {
            id: 1,
            title: "A".to_string(),
            cover_url: None,
        };
        let json = json!({ "id": 1, "title": "A", "coverUrl": null });
        assert_eq!(serde_json::to_value(&entry).unwrap(), json);
        assert_eq!(serde_json::from_value::<AnilistEntry>(json).unwrap(), entry);
    }
}
