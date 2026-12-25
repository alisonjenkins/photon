//! What the account has set about a room for itself: favourite, low priority, archived, and read
//! or unread. The homeserver keeps each as the account's own data, so its other clients share it
//! and nobody else sees it.

use matrix_sdk::Room;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnyRoomAccountDataEvent;
use matrix_sdk::ruma::events::RoomAccountDataEventType;
use matrix_sdk::ruma::events::tag::TagInfo;
use matrix_sdk::ruma::events::tag::TagName;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk_ui::timeline::RoomExt as _;
use photon_api::room_menu::Place;

use crate::SignedIn;
use crate::timeline::read_to_end;

/// The account's own data about a room that says from which event it was marked unread, as
/// `event_id`; empty once the room is read. Matrix has no such mark: `m.marked_unread` is only
/// on or off, and the read markers do not go back.
const UNREAD_FROM: &str = "com.alisonjenkins.photon.unread_from";
/// The account's own data about a space that says where it is among the top-level ones, as
/// `order` (MSC3230). Element keeps the order of its spaces the same way.
const SPACE_ORDER: &str = "org.matrix.msc3230.space_order";
/// The longest `order` that counts.
const LONGEST_ORDER: usize = 50;
/// How the tag of an archived room starts; the rest is the time of its newest message then, in
/// milliseconds. Matrix has no tag for this. With the time in the name, archiving is one
/// request, and a room archived again gets another tag, which the room list notices.
const ARCHIVED: &str = "u.com.alisonjenkins.photon.archived.";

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
    /// Put away until something new is said in it: no newer message has come since.
    pub archived: bool,
    /// The heading of the user's own that the room is under: its tag `u.<heading>`.
    pub own_section: Option<String>,
    /// Where the user put the room by hand among the favourites, or else under their heading.
    pub place: Option<Place>,
    /// Where the user put this space among the top-level ones: they are sorted by it.
    pub space_order: Option<String>,
}

impl RoomMarks {
    /// `room`'s marks, from the SDK's store. Another client may have set both tags; the
    /// favourite one wins.
    pub(crate) async fn of(room: &Room) -> Self {
        let newest = room.latest_event_timestamp().map_or(0, |at| at.get().into());
        let own_section = own_section(room).await;
        Self {
            place: place(room, own_section.as_deref()).await,
            tag: if room.is_favourite() {
                RoomTag::Favourite
            } else if room.is_low_priority() {
                RoomTag::LowPriority
            } else {
                RoomTag::None
            },
            unread: room.is_marked_unread(),
            archived: archived_tags(room)
                .await
                .iter()
                .any(|(_, until)| *until >= newest),
            own_section,
            space_order: if room.is_space() {
                space_order(room).await
            } else {
                None
            },
        }
    }
}

/// Whether `event` is the account putting a space somewhere among the top-level ones.
pub fn is_space_order(event: &Raw<AnyRoomAccountDataEvent>) -> bool {
    let kind = event.get_field::<String>("type");
    kind.is_ok_and(|kind| kind.as_deref() == Some(SPACE_ORDER))
}

/// `space`'s order, if it has a valid one. A store failure gives none and a warning.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn space_order(space: &Room) -> Option<String> {
    let stored = space
        .account_data(RoomAccountDataEventType::from(SPACE_ORDER))
        .await
        .inspect_err(|error| tracing::warn!(%error, "cannot read a space's order"))
        .ok()??;
    let event: serde_json::Value = serde_json::from_str(stored.json().get()).ok()?;
    let order = event.get("content")?.get("order")?.as_str()?;
    let valid = order.len() <= LONGEST_ORDER && order.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    valid.then(|| order.to_owned())
}

/// The tags that say `room` was archived, each with the time of the newest message then. A
/// store failure gives none and a warning.
async fn archived_tags(room: &Room) -> Vec<(TagName, u64)> {
    let tags = room.tags().await.unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read a room's tags");
        None
    });
    tags.unwrap_or_default()
        .into_keys()
        .filter_map(|tag| {
            let until = tag.as_ref().strip_prefix(ARCHIVED)?.parse().ok()?;
            Some((tag, until))
        })
        .collect()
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

/// The tag that says where `room` is in the list, and so holds its place there: the favourite
/// one, or else that of the heading `own_section`.
fn placing_tag(room: &Room, own_section: Option<&str>) -> Option<TagName> {
    if room.is_favourite() {
        return Some(TagName::Favorite);
    }
    own_section.map(|name| TagName::from(format!("{OWN}{name}")))
}

/// Where the user put `room` by hand. A store failure gives none and a warning.
async fn place(room: &Room, own_section: Option<&str>) -> Option<Place> {
    let tag = placing_tag(room, own_section)?;
    let tags = room.tags().await.unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read a room's tags");
        None
    })?;
    tags.get(&tag)?.order.map(Place::new)
}

/// Why a room was not marked.
#[derive(Debug, thiserror::Error)]
pub enum RoomMarkError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the room is neither a favourite nor under a heading")]
    NoHeading,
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
/// away a mark set by [`mark_room_unread`]. With `private`, nobody else in the room is told.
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
pub async fn mark_room_read(
    signed_in: &SignedIn,
    room_id: &str,
    private: bool,
) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    let timeline = room
        .timeline_builder()
        .build()
        .await
        .map_err(RoomMarkError::Open)?;
    let had_events = read_to_end(&timeline, private)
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
    let room = room_of(signed_in, room_id)?;
    forget_unread_from(&room)
        .await
        .map_err(RoomMarkError::Request)?;
    room.set_unread_flag(true)
        .await
        .map_err(RoomMarkError::Request)?;
    tracing::info!("room marked unread");
    Ok(())
}

/// Mark the room `room_id` unread from its event `event_id` on, to come back to it there. Other
/// clients see the room as unread; only Photon knows from where.
///
/// # Errors
/// As [`mark_room_unread`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.mark_unread_from", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn mark_unread_from(
    signed_in: &SignedIn,
    room_id: &str,
    event_id: &str,
) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    // Where from goes first, so no client sees the room unread without it.
    set_unread_from(&room, Some(event_id))
        .await
        .map_err(RoomMarkError::Request)?;
    room.set_unread_flag(true)
        .await
        .map_err(RoomMarkError::Request)?;
    tracing::info!("room marked unread from a message");
    Ok(())
}

/// The event `room` was marked unread from, while it is still marked unread: another client may
/// have read the room since without knowing of ours.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn unread_from(room: &Room) -> Option<String> {
    if !room.is_marked_unread() {
        return None;
    }
    stored_unread_from(room).await
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn stored_unread_from(room: &Room) -> Option<String> {
    let stored = room
        .account_data(RoomAccountDataEventType::from(UNREAD_FROM))
        .await
        .inspect_err(|error| tracing::warn!(%error, "where the room is unread from not read"))
        .ok()??;
    let event: serde_json::Value = serde_json::from_str(stored.json().get()).ok()?;
    let id = event.get("content")?.get("event_id")?.as_str()?;
    Some(id.to_owned())
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn set_unread_from(room: &Room, event_id: Option<&str>) -> matrix_sdk::Result<()> {
    let content = event_id.map_or_else(
        || serde_json::json!({}),
        |id| serde_json::json!({ "event_id": id }),
    );
    let content = Raw::new(&content)?.cast_unchecked();
    room.set_account_data_raw(RoomAccountDataEventType::from(UNREAD_FROM), content)
        .await?;
    Ok(())
}

/// Forget where `room` was marked unread from. Nothing is sent when that is not known.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn forget_unread_from(room: &Room) -> matrix_sdk::Result<()> {
    if stored_unread_from(room).await.is_some() {
        set_unread_from(room, None).await?;
    }
    Ok(())
}

/// Archive the room `room_id` until something new is said in it, or bring it back.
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
#[tracing::instrument(name = "room.archive", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn set_room_archived(
    signed_in: &SignedIn,
    room_id: &str,
    archived: bool,
) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    let before = archived_tags(&room).await;
    let kept = if archived {
        let until = room
            .latest_event_timestamp()
            .unwrap_or_else(MilliSecondsSinceUnixEpoch::now);
        let tag = TagName::from(format!("{ARCHIVED}{}", until.get()));
        room.set_tag(tag.clone(), TagInfo::new())
            .await
            .map_err(RoomMarkError::Request)?;
        Some(tag)
    } else {
        None
    };
    for (tag, _) in before {
        if Some(&tag) != kept.as_ref() {
            room.remove_tag(tag).await.map_err(RoomMarkError::Request)?;
        }
    }
    tracing::info!("room archived or brought back");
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

/// Put the room `room_id` at `place` among the favourites, or else under the user's own heading
/// that it is under.
///
/// # Errors
/// [`RoomMarkError::UnknownRoom`] or [`RoomMarkError::NoHeading`] before anything is sent;
/// [`RoomMarkError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.place", skip(signed_in, place), fields(session_id = %signed_in.session_id))]
pub async fn place_room(
    signed_in: &SignedIn,
    room_id: &str,
    place: Place,
) -> Result<(), RoomMarkError> {
    let room = room_of(signed_in, room_id)?;
    let own_section = own_section(&room).await;
    let tag = placing_tag(&room, own_section.as_deref()).ok_or(RoomMarkError::NoHeading)?;
    let mut info = TagInfo::new();
    info.order = Some(place.order());
    room.set_tag(tag, info)
        .await
        .map_err(RoomMarkError::Request)?;
    tracing::info!("room put in its place");
    Ok(())
}

/// Sort the space `room_id` among the top-level ones by `order`: up to 50 characters of printable
/// ASCII.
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
#[tracing::instrument(name = "space.order", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn order_space(
    signed_in: &SignedIn,
    room_id: &str,
    order: &str,
) -> Result<(), RoomMarkError> {
    let space = room_of(signed_in, room_id)?;
    let content = Raw::new(&serde_json::json!({ "order": order }))
        .map_err(|error| RoomMarkError::Request(error.into()))?
        .cast_unchecked();
    space
        .set_account_data_raw(RoomAccountDataEventType::from(SPACE_ORDER), content)
        .await
        .map_err(RoomMarkError::Request)?;
    tracing::info!("space put in its place");
    Ok(())
}
