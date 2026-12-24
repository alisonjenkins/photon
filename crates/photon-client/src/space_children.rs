//! The rooms a space holds: reading them in the space's own order, and changing them.

use std::collections::HashMap;

use matrix_sdk::Room;
use matrix_sdk::deserialized_responses::SyncOrStrippedState;
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::events::{StateEventType, SyncStateEvent};
use matrix_sdk::ruma::{OwnedServerName, RoomId, SpaceChildOrder};
use matrix_sdk::{RoomDisplayName, RoomState};

use crate::SignedIn;
use crate::space_rooms::space_rooms;

/// A room or space in a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceChild {
    pub room_id: String,
    /// `None` when neither this account nor the homeserver can say.
    pub name: Option<String>,
    /// An `mxc://` URI.
    pub avatar: Option<String>,
    /// Where it stands, as the space's admins set it. Children with none come last.
    pub order: Option<String>,
    /// This account is in it.
    pub joined: bool,
}

/// What a space holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpaceChildren {
    /// In the space's order.
    pub children: Vec<SpaceChild>,
    /// This account may change them.
    pub may_change: bool,
}

/// One change to what a space holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceChildEdit {
    /// Put this room in the space, after the others.
    Add(String),
    /// Take this room out. The room itself stays as it is.
    Remove(String),
    /// Give this child this place: up to 50 ASCII characters, sorted as text.
    Order(String, String),
}

/// Why a space's children were not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum SpaceChildrenError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("{room_id} is not in the space")]
    NotInSpace { room_id: String },
    #[error("a place in the space may not be {order:?}")]
    InvalidOrder { order: String },
    #[error("the space's children could not be read or changed")]
    Request(#[source] matrix_sdk::Error),
}

/// What the space `space_id` holds, in its order.
///
/// # Errors
/// [`SpaceChildrenError::UnknownRoom`] for a space this account does not know;
/// [`SpaceChildrenError::Request`] when its children cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "space.children", skip_all, fields(session_id = %signed_in.session_id, space_id))]
pub async fn space_children(
    signed_in: &SignedIn,
    space_id: &str,
) -> Result<SpaceChildren, SpaceChildrenError> {
    let space = known(signed_in, space_id)?;
    let mut children = Vec::new();
    for (room_id, content, _) in held(&space).await? {
        let room = signed_in.client.get_room(&room_id);
        let room = room.filter(|room| room.state() == RoomState::Joined);
        let (name, avatar) = match &room {
            Some(room) => (
                room.display_name().await.ok().and_then(|name| named(&name)),
                room.avatar_url().map(|url| url.to_string()),
            ),
            None => (None, None),
        };
        children.push(SpaceChild {
            room_id: room_id.to_string(),
            name,
            avatar,
            order: content.order.map(|order| order.to_string()),
            joined: room.is_some(),
        });
    }
    name_others(signed_in, space_id, &mut children).await;
    let may_change = space.power_levels().await.is_ok_and(|levels| {
        levels.user_can_send_state(space.own_user_id(), StateEventType::SpaceChild)
    });
    Ok(SpaceChildren {
        children,
        may_change,
    })
}

/// Make `edit` to the space `space_id`.
///
/// # Errors
/// [`SpaceChildrenError::UnknownRoom`], [`SpaceChildrenError::NotInSpace`] and
/// [`SpaceChildrenError::InvalidOrder`] before anything is sent;
/// [`SpaceChildrenError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "space.edit_child", skip_all, fields(session_id = %signed_in.session_id, space_id))]
pub async fn edit_space_child(
    signed_in: &SignedIn,
    space_id: &str,
    edit: &SpaceChildEdit,
) -> Result<(), SpaceChildrenError> {
    let space = known(signed_in, space_id)?;
    let (child, content) = match edit {
        SpaceChildEdit::Add(room_id) => {
            let room = known(signed_in, room_id)?;
            (
                room.room_id().to_owned(),
                SpaceChildEventContent::new(servers(&room).await?),
            )
        }
        SpaceChildEdit::Remove(room_id) => {
            let room = parsed(room_id)?;
            // A child with no servers is not one (spec, `m.space.child`).
            (room, SpaceChildEventContent::new(Vec::new()))
        }
        SpaceChildEdit::Order(room_id, order) => {
            let held = held(&space).await?;
            let child = held.into_iter().find(|(id, ..)| id == room_id);
            let (room, mut content, _) = child.ok_or_else(|| SpaceChildrenError::NotInSpace {
                room_id: room_id.clone(),
            })?;
            let order =
                SpaceChildOrder::parse(order).map_err(|_| SpaceChildrenError::InvalidOrder {
                    order: order.clone(),
                })?;
            content.order = Some(order);
            (room, content)
        }
    };
    space
        .send_state_event_for_key(&child, content)
        .await
        .map_err(SpaceChildrenError::Request)?;
    tracing::info!("space changed");
    Ok(())
}

type Held = (
    matrix_sdk::ruma::OwnedRoomId,
    SpaceChildEventContent,
    matrix_sdk::ruma::MilliSecondsSinceUnixEpoch,
);

/// The children `space` names, in its order: those with a place by it, then the others, oldest
/// first.
async fn held(space: &Room) -> Result<Vec<Held>, SpaceChildrenError> {
    let events = space
        .get_state_events_static::<SpaceChildEventContent>()
        .await
        .map_err(SpaceChildrenError::Request)?;
    let mut held: Vec<Held> = events
        .into_iter()
        .filter_map(|raw| match raw.deserialize().ok()? {
            SyncOrStrippedState::Sync(SyncStateEvent::Original(event))
                if !event.content.via.is_empty() =>
            {
                Some((event.state_key, event.content, event.origin_server_ts))
            }
            _ => None,
        })
        .collect();
    held.sort_by(|(a, first, first_at), (b, second, second_at)| {
        let place = |content: &SpaceChildEventContent| {
            let order = content.order.as_ref().map(ToString::to_string);
            (order.is_none(), order)
        };
        place(first)
            .cmp(&place(second))
            .then_with(|| first_at.cmp(second_at))
            .then_with(|| a.cmp(b))
    });
    Ok(held)
}

/// Name the children this account is not in, as the homeserver lists them. Without it they go
/// by their ids.
async fn name_others(signed_in: &SignedIn, space_id: &str, children: &mut [SpaceChild]) {
    /// As many pages as a card is worth waiting for.
    const PAGES: usize = 5;
    let mut unnamed: HashMap<String, &mut SpaceChild> = children
        .iter_mut()
        .filter(|child| child.name.is_none())
        .map(|child| (child.room_id.clone(), child))
        .collect();
    let mut since = None;
    for _ in 0..PAGES {
        if unnamed.is_empty() {
            return;
        }
        let page = match space_rooms(signed_in, space_id, since.take()).await {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(%error, "rooms of the space not named; they go by their ids");
                return;
            }
        };
        for room in page.rooms {
            if let Some(child) = unnamed.remove(&room.room_id) {
                child.name = room.name.or(room.alias);
                child.avatar = room.avatar;
            }
        }
        since = page.next;
        if since.is_none() {
            return;
        }
    }
}

/// The servers to join `room` through: those the SDK picks, else the account's own, which is in
/// it.
async fn servers(room: &Room) -> Result<Vec<OwnedServerName>, SpaceChildrenError> {
    let route = room.route().await.map_err(SpaceChildrenError::Request)?;
    if route.is_empty() {
        return Ok(vec![room.own_user_id().server_name().to_owned()]);
    }
    Ok(route)
}

fn named(name: &RoomDisplayName) -> Option<String> {
    (*name != RoomDisplayName::Empty).then(|| name.to_string())
}

fn parsed(room_id: &str) -> Result<matrix_sdk::ruma::OwnedRoomId, SpaceChildrenError> {
    RoomId::parse(room_id).map_err(|_| SpaceChildrenError::UnknownRoom {
        room_id: room_id.to_owned(),
    })
}

fn known(signed_in: &SignedIn, room_id: &str) -> Result<Room, SpaceChildrenError> {
    let room = signed_in.client.get_room(&parsed(room_id)?);
    room.ok_or_else(|| SpaceChildrenError::UnknownRoom {
        room_id: room_id.to_owned(),
    })
}
