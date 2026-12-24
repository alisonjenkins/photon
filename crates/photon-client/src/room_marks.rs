//! What the account has set about a room for itself: favourite, low priority, and read or
//! unread. The homeserver keeps each as the account's own data, so its other clients share it
//! and nobody else sees it.

use matrix_sdk::Room;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::tag::TagInfo;
use matrix_sdk::ruma::events::tag::TagName;
use matrix_sdk_ui::timeline::RoomExt as _;

use crate::SignedIn;
use crate::timeline::read_to_end;

/// How a tag the user named starts, as Matrix has it.
const OWN: &str = "u.";

/// How the tags start that Photon keeps for itself, which name no heading.
const RESERVED: &str = "u.com.alisonjenkins.photon.";

/// Where the account keeps a room in its list: at most one of the two tags is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RoomTag {
    #[default]
    None,
    /// `m.favourite`.
    Favourite,
    /// `m.lowpriority`.
    LowPriority,
}

/// What the account has set about a room for itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomMarks {
    pub tag: RoomTag,
    /// Marked unread by hand (`m.marked_unread`), whatever has been read in it.
    pub unread: bool,
    /// The heading of the user's own that the room is under: its tag `u.<heading>`.
    pub own_section: Option<String>,
}

impl RoomMarks {
    /// `room`'s marks, from the SDK's store. Another client may have set both tags; the
    /// favourite one wins.
    pub(crate) async fn of(room: &Room) -> Self {
        Self {
            tag: if room.is_favourite() {
                RoomTag::Favourite
            } else if room.is_low_priority() {
                RoomTag::LowPriority
            } else {
                RoomTag::None
            },
            unread: room.is_marked_unread(),
            own_section: own_section(room).await,
        }
    }
}

/// The heading `room` is under: the first by name, should another client have set more tags. A
/// store failure gives none and a warning.
async fn own_section(room: &Room) -> Option<String> {
    let tags = room.tags().await.unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read a room's tags");
        None
    })?;
    tags.keys()
        .map(AsRef::<str>::as_ref)
        .filter(|tag| !tag.starts_with(RESERVED))
        .filter_map(|tag| tag.strip_prefix(OWN))
        .filter(|name| !name.trim().is_empty())
        .min()
        .map(ToOwned::to_owned)
}

/// Why a room was not marked.
#[derive(Debug, thiserror::Error)]
pub enum RoomMarkError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not take the mark")]
    Request(#[source] matrix_sdk::Error),
    #[error("the room's messages could not be read")]
    Open(#[source] matrix_sdk_ui::timeline::Error),
}

fn room_of(signed_in: &SignedIn, room_id: &str) -> Result<Room, RoomMarkError> {
    RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| RoomMarkError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// Give the room `room_id` the tag `tag`, in place of the one it has.
///
/// # Errors
/// [`RoomMarkError::UnknownRoom`] before anything is sent; [`RoomMarkError::Request`] when the
/// homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.tag", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn set_room_tag(
    signed_in: &SignedIn,
    room_id: &str,
    tag: RoomTag,
) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    match tag {
        // The SDK takes the other tag away as it sets one.
        RoomTag::Favourite => room.set_is_favourite(true, None).await,
        RoomTag::LowPriority => room.set_is_low_priority(true, None).await,
        RoomTag::None => untag(&room).await,
    }
    .map_err(RoomMarkError::Request)?;
    tracing::info!("room tagged");
    Ok(())
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn untag(room: &Room) -> matrix_sdk::Result<()> {
    if room.is_favourite() {
        room.set_is_favourite(false, None).await?;
    }
    if room.is_low_priority() {
        room.set_is_low_priority(false, None).await?;
    }
    Ok(())
}

/// Mark the room `room_id` read up to its newest event, whether or not it is open, and take
/// away a mark set by [`mark_room_unread`].
///
/// # Errors
/// [`RoomMarkError::UnknownRoom`] before anything is sent; [`RoomMarkError::Open`] and
/// [`RoomMarkError::Request`] when the room cannot be read, or the homeserver refuses or cannot
/// be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.mark_read", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn mark_room_read(signed_in: &SignedIn, room_id: &str) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    let timeline = room
        .timeline_builder()
        .build()
        .await
        .map_err(RoomMarkError::Open)?;
    let had_events = read_to_end(&timeline)
        .await
        .map_err(RoomMarkError::Request)?;
    tracing::info!(had_events, "room marked read from the list");
    Ok(())
}

/// Mark the room `room_id` unread, as a reminder to come back to it.
///
/// # Errors
/// [`RoomMarkError::UnknownRoom`] before anything is sent; [`RoomMarkError::Request`] when the
/// homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.mark_unread", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn mark_room_unread(signed_in: &SignedIn, room_id: &str) -> Result<(), RoomMarkError> {
    room_of(signed_in, room_id)?
        .set_unread_flag(true)
        .await
        .map_err(RoomMarkError::Request)?;
    tracing::info!("room marked unread");
    Ok(())
}

/// Put the room `room_id` under the user's own heading `section`, in place of the one it is
/// under, or under none.
///
/// # Errors
/// [`RoomMarkError::UnknownRoom`] before anything is sent; [`RoomMarkError::Request`] when the
/// homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.own_section", skip_all, fields(room_id, session_id = %signed_in.session_id))]
pub async fn set_own_section(
    signed_in: &SignedIn,
    room_id: &str,
    section: Option<&str>,
) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    let before = own_section(&room).await;
    if before.as_deref() == section {
        return Ok(());
    }
    let tag = |name: &str| TagName::from(format!("{OWN}{name}"));
    if let Some(section) = section {
        room.set_tag(tag(section), TagInfo::new())
            .await
            .map_err(RoomMarkError::Request)?;
    }
    if let Some(before) = before {
        room.remove_tag(tag(&before))
            .await
            .map_err(RoomMarkError::Request)?;
    }
    tracing::info!("room moved under another heading");
    Ok(())
}
