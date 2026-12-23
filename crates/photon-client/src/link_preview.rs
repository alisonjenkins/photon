//! What a link leads to, as the homeserver reads it.

use std::fmt;
use std::time::Duration;

use matrix_sdk::EncryptionState;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::api::client::authenticated_media::get_media_preview;
use serde::Deserialize;
use serde_json::Value;

use crate::SignedIn;

/// How long the homeserver gets to read a page.
const PATIENCE: Duration = Duration::from_secs(20);

/// The page behind a link.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkedPage {
    pub title: String,
    pub site: Option<String>,
    pub description: Option<String>,
    /// The page's picture, an `mxc://` URI: the homeserver keeps a copy.
    pub picture: Option<String>,
}

// What people link to stays out of logs.
impl fmt::Debug for LinkedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkedPage")
            .field("picture", &self.picture.is_some())
            .finish_non_exhaustive()
    }
}

/// Why a link was not looked up.
#[derive(Debug, thiserror::Error)]
pub enum LinkPreviewError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("{room_id} is encrypted, or may be, so its links are kept from the homeserver")]
    Private { room_id: String },
    /// The error is told by its kind alone: its text can hold the link.
    #[error("the homeserver could not read the page")]
    Fetch,
}

/// The `OpenGraph` data homeservers send. A page can put anything in it, so a value of another
/// type than text is left out.
#[derive(Deserialize)]
struct OpenGraph {
    #[serde(rename = "og:title", default)]
    title: Value,
    #[serde(rename = "og:site_name", default)]
    site: Value,
    #[serde(rename = "og:description", default)]
    description: Value,
    #[serde(rename = "og:image", default)]
    image: Value,
}

/// Ask the homeserver what `url`, a link in `room_id`, leads to.
///
/// `None` when the page says nothing about itself. This tells the homeserver of the link, so in
/// a room that is not known to be unencrypted it is done only `even_encrypted`.
///
/// # Errors
/// [`LinkPreviewError::UnknownRoom`], [`LinkPreviewError::Private`], or
/// [`LinkPreviewError::Fetch`] when the homeserver does not do previews or cannot reach the
/// page.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "link.preview", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn link_preview(
    signed_in: &SignedIn,
    room_id: &str,
    url: &str,
    even_encrypted: bool,
) -> Result<Option<LinkedPage>, LinkPreviewError> {
    let room = RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| LinkPreviewError::UnknownRoom {
            room_id: room_id.to_owned(),
        })?;
    if !even_encrypted && !matches!(room.encryption_state(), EncryptionState::NotEncrypted) {
        return Err(LinkPreviewError::Private {
            room_id: room_id.to_owned(),
        });
    }
    // Asked once: a homeserver answers 502 for a page it cannot reach, and the SDK would go on
    // asking for that.
    let once = RequestConfig::new().disable_retry().timeout(PATIENCE);
    let answer = signed_in
        .client
        .send(get_media_preview::v1::Request::new(url.to_owned()))
        .with_request_config(once)
        .await
        .map_err(|_| LinkPreviewError::Fetch)?;
    Ok(answer.data.and_then(|data| page(data.get())))
}

fn page(data: &str) -> Option<LinkedPage> {
    let page: OpenGraph = serde_json::from_str(data).ok()?;
    let words = |value: Value| {
        let words = value.as_str()?.split_whitespace().collect::<Vec<_>>();
        (!words.is_empty()).then(|| words.join(" "))
    };
    Some(LinkedPage {
        title: words(page.title)?,
        site: words(page.site),
        description: words(page.description),
        picture: words(page.image)
            .filter(|image| OwnedMxcUri::from(image.as_str()).is_valid()),
    })
}

#[cfg(test)]
mod tests {
    use super::page;

    #[test]
    fn a_page_needs_a_title_and_odd_values_are_left_out() {
        let read = page(
            r#"{"og:title": " A  film\n", "og:site_name": 5, "og:description": "",
                "og:image": "https://tracker.example.org/p.png", "og:image:width": 40}"#,
        );
        assert_eq!(
            read.map(|page| (page.title, page.site, page.description, page.picture)),
            Some(("A film".to_owned(), None, None, None))
        );
        assert!(page(r#"{"og:description": "words"}"#).is_none());
        assert!(page("[]").is_none());
    }
}
