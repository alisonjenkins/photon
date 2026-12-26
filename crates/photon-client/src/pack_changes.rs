//! Making and changing a room's packs of custom emoji and stickers (MSC2545), for those with
//! the power.
//!
//! Packs are written under the name in the spec, and again under the one clients used before, as
//! some know only that.

use matrix_sdk::Room;
use matrix_sdk::ruma::events::StateEventType;
use serde_json::Value;

use crate::ImagePacksError;
use crate::ModerationError;
use crate::PackId;
use crate::RawPack;
use crate::SignedIn;
use crate::image_packs::OLD_PACK;
use crate::image_packs::PACK;
use crate::image_packs::image_packs;
use crate::moderation::room_of;

/// The packs of one room, and whether the account may change them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomPacks {
    pub packs: Vec<RawPack>,
    pub may_change: bool,
}

/// Why a room's packs were not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum PackChangeError {
    #[error(transparent)]
    Room(#[from] ModerationError),
    #[error(transparent)]
    Read(#[from] ImagePacksError),
    #[error("the pack is not one a room can keep")]
    Content(#[source] serde_json::Error),
    #[error("the file is not a PNG, JPEG, GIF or WebP picture")]
    NotAPicture,
    #[error("the homeserver did not take the picture")]
    Upload(#[source] matrix_sdk::Error),
    #[error("the homeserver did not take the change")]
    Request(#[source] matrix_sdk::Error),
}

/// The packs of the room `room_id`, and whether the account may change them.
///
/// # Errors
/// [`PackChangeError::Room`] for a room this account does not know; [`PackChangeError::Read`]
/// when the homeserver does not answer.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn room_packs(signed_in: &SignedIn, room_id: &str) -> Result<RoomPacks, PackChangeError> {
    let room = room_of(signed_in, room_id)?;
    let packs = image_packs(signed_in, &[room_id.to_owned()]).await?;
    let levels = room.power_levels_or_default().await;
    let event = StateEventType::from(PACK);
    Ok(RoomPacks {
        packs,
        may_change: levels.user_can_send_state(room.own_user_id(), event),
    })
}

/// Makes the pack `id` be `content`, or takes it away with `None`. `was` is what it held when
/// the change began. When somebody else changed it since then nothing is done, and the answer
/// is `false`.
///
/// # Errors
/// As [`room_packs`]; [`PackChangeError::Content`] for `content` that is no JSON, and
/// [`PackChangeError::Request`] when the homeserver refuses, as it does without the power to.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "image_packs.change", skip_all, fields(session_id = %signed_in.session_id, room_id = %id.room_id, deletes = content.is_none()))]
pub async fn set_pack(
    signed_in: &SignedIn,
    id: &PackId,
    was: Option<&str>,
    content: Option<&str>,
) -> Result<bool, PackChangeError> {
    let room = room_of(signed_in, &id.room_id)?;
    let content = content.map(serde_json::from_str).transpose();
    let content = content.map_err(PackChangeError::Content)?;
    let packs = image_packs(signed_in, std::slice::from_ref(&id.room_id)).await?;
    let now = packs.iter().find(|pack| pack.id == *id);
    if !same(was, now.map(|pack| &*pack.content)) {
        tracing::info!("the pack was changed by somebody else meanwhile");
        return Ok(false);
    }
    // An empty pack is none, as no state event can be taken away.
    let gone = Value::Object(serde_json::Map::new());
    let content = content.unwrap_or(gone);
    send(&room, PACK, &id.key, content.clone()).await?;
    // The pack is changed by now. Without this only the apps that know the old name miss it.
    if let Err(error) = send(&room, OLD_PACK, &id.key, content).await {
        tracing::warn!(%error, "the pack is not kept under its old name");
    }
    tracing::info!("a pack of the room changed");
    Ok(true)
}

/// Whether two packs, or the lack of one, hold the same. The homeserver may write the JSON of
/// one in another way than it was sent.
fn same(one: Option<&str>, other: Option<&str>) -> bool {
    let read = |content: Option<&str>| -> Value {
        let read = content.and_then(|content| serde_json::from_str(content).ok());
        // Taken away is the same as never there.
        read.filter(|value| *value != serde_json::json!({}))
            .unwrap_or_default()
    };
    read(one) == read(other)
}

async fn send(room: &Room, name: &str, key: &str, content: Value) -> Result<(), PackChangeError> {
    room.send_state_event_raw(name, key, content)
        .await
        .map(|_| ())
        .map_err(PackChangeError::Request)
}

/// Uploads `bytes`, a picture for a pack, and returns its address. It is not encrypted, as
/// Matrix has no encrypted packs.
///
/// # Errors
/// [`PackChangeError::NotAPicture`] before anything is sent; [`PackChangeError::Upload`] when
/// the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "image_packs.upload", skip_all, fields(session_id = %signed_in.session_id, bytes = bytes.len()))]
pub async fn upload_emoji(signed_in: &SignedIn, bytes: Vec<u8>) -> Result<String, PackChangeError> {
    let kind = crate::picture_type(&bytes)
        .and_then(|kind| kind.parse().ok())
        .ok_or(PackChangeError::NotAPicture)?;
    let sent = signed_in.client.media().upload(&kind, bytes, None).await;
    let sent = sent.map_err(PackChangeError::Upload)?;
    Ok(sent.content_uri.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_is_the_same_however_its_json_is_written() {
        assert!(same(Some(r#"{"a":1,"b":[]}"#), Some(r#"{ "b": [], "a": 1 }"#)));
        assert!(!same(Some(r#"{"a":1}"#), Some(r#"{"a":2}"#)));
        assert!(!same(None, Some(r#"{"a":2}"#)));
        assert!(!same(Some(r#"{"a":2}"#), None));
        assert!(same(None, Some("{}")));
        assert!(same(None, None));
    }
}
