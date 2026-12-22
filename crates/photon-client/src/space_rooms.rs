//! The rooms of a space, whether or not the account is in them.

use std::collections::HashMap;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::api::client::space::SpaceHierarchyRoomsChunk;
use matrix_sdk::ruma::api::client::space::get_hierarchy::v1::Request;
use matrix_sdk::ruma::events::SyncStateEvent;
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::{RoomId, uint};

use crate::SignedIn;
use crate::public_rooms::{ListedRoom, RoomPage};

/// Why a space's rooms were not read.
#[derive(Debug, thiserror::Error)]
pub enum SpaceRoomsError {
    #[error("{room_id} is not a space this account knows")]
    UnknownSpace { room_id: String },
    #[error("the space's rooms could not be read")]
    Request(#[source] matrix_sdk::HttpError),
}

/// The rooms and spaces directly in the space `space_id`: the page `since` names, or the first.
///
/// # Errors
/// [`SpaceRoomsError::UnknownSpace`] before anything is sent; [`SpaceRoomsError::Request`] when
/// the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "rooms.space", skip_all, fields(session_id = %signed_in.session_id, space_id))]
pub async fn space_rooms(
    signed_in: &SignedIn,
    space_id: &str,
    since: Option<String>,
) -> Result<RoomPage, SpaceRoomsError> {
    let unknown = || SpaceRoomsError::UnknownSpace {
        room_id: space_id.to_owned(),
    };
    let id = RoomId::parse(space_id).map_err(|_| unknown())?;
    let space = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    let mut request = Request::new(id);
    request.from = since;
    request.limit = Some(uint!(30));
    request.max_depth = Some(uint!(1));
    let page = signed_in
        .client
        .send(request)
        .await
        .map_err(SpaceRoomsError::Request)?;
    let via = servers(&space).await;
    tracing::debug!(rooms = page.rooms.len(), "space rooms read");
    Ok(RoomPage {
        rooms: page
            .rooms
            .into_iter()
            // The space heads its own list.
            .filter(|room| room.summary.room_id != space.room_id())
            .map(|room| listed(room, &via))
            .collect(),
        next: page.next_batch,
    })
}

fn listed(room: SpaceHierarchyRoomsChunk, via: &HashMap<String, Vec<String>>) -> ListedRoom {
    let room = room.summary;
    let room_id = room.room_id.to_string();
    ListedRoom {
        via: via.get(&room_id).cloned().unwrap_or_default(),
        room_id,
        alias: room.canonical_alias.map(|alias| alias.to_string()),
        name: room.name,
        topic: room.topic.filter(|topic| !topic.trim().is_empty()),
        avatar: room.avatar_url.map(|url| url.to_string()),
        people: room.num_joined_members.into(),
    }
}

/// The servers `space` says each of its rooms can be joined through. A room on a server this
/// account's own has never met can only be reached that way.
async fn servers(space: &Room) -> HashMap<String, Vec<String>> {
    let children = space
        .get_state_events_static::<SpaceChildEventContent>()
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "cannot read a space's children; its rooms get no servers");
            Vec::new()
        });
    children
        .into_iter()
        .filter_map(|raw| match raw.deserialize().ok()? {
            SyncOrStrippedState::Sync(SyncStateEvent::Original(event)) => Some((
                event.state_key.to_string(),
                event.content.via.iter().map(ToString::to_string).collect(),
            )),
            _ => None,
        })
        .collect()
}
