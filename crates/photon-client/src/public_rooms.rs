//! The homeserver's directory of public rooms.

use matrix_sdk::ruma::api::client::directory::get_public_rooms_filtered::v3::Request;
use matrix_sdk::ruma::directory::{Filter, PublicRoomsChunk};
use matrix_sdk::ruma::uint;

use crate::SignedIn;

/// A room as a directory lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedRoom {
    pub room_id: String,
    pub alias: Option<String>,
    pub name: Option<String>,
    pub topic: Option<String>,
    /// An `mxc://` URI.
    pub avatar: Option<String>,
    pub people: u64,
    /// Servers to join it through, besides this account's own.
    pub via: Vec<String>,
}

/// One page of a list of rooms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomPage {
    pub rooms: Vec<ListedRoom>,
    /// What to ask for the next page with; `None` on the last.
    pub next: Option<String>,
}

/// The directory could not be read.
#[derive(Debug, thiserror::Error)]
#[error("the homeserver's public rooms could not be read")]
pub struct PublicRoomsError(#[source] matrix_sdk::HttpError);

/// The public rooms `query` finds, or all of them when it is blank: the page `since` names, or
/// the first.
///
/// # Errors
/// [`PublicRoomsError`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "rooms.public", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn public_rooms(
    signed_in: &SignedIn,
    query: &str,
    since: Option<String>,
) -> Result<RoomPage, PublicRoomsError> {
    let mut filter = Filter::new();
    filter.generic_search_term = Some(query.trim().to_owned()).filter(|term| !term.is_empty());
    let mut request = Request::new();
    request.filter = filter;
    request.limit = Some(uint!(30));
    request.since = since;
    let page = signed_in
        .client
        .public_rooms_filtered(request)
        .await
        .map_err(PublicRoomsError)?;
    tracing::debug!(rooms = page.chunk.len(), "public rooms read");
    Ok(RoomPage {
        rooms: page.chunk.into_iter().map(listed).collect(),
        next: page.next_batch,
    })
}

fn listed(room: PublicRoomsChunk) -> ListedRoom {
    ListedRoom {
        room_id: room.room_id.to_string(),
        alias: room.canonical_alias.map(|alias| alias.to_string()),
        name: room.name,
        topic: room.topic.filter(|topic| !topic.trim().is_empty()),
        avatar: room.avatar_url.map(|url| url.to_string()),
        people: room.num_joined_members.into(),
        via: Vec::new(),
    }
}
