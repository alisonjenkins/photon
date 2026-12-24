//! How a room notifies: the push rule chosen for it, and the account's default.

use matrix_sdk::Room;
use matrix_sdk::notification_settings::{
    IsEncrypted, IsOneToOne, NotificationSettings, RoomNotificationMode,
};
use matrix_sdk::ruma::RoomId;
use photon_api::room_notify::{NotifyMode, RoomNotify};

use crate::SignedIn;

/// Why a room's notifications were not changed.
#[derive(Debug, thiserror::Error)]
pub enum SetRoomNotifyError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the homeserver did not take the push rule")]
    Request(#[source] matrix_sdk::NotificationSettingsError),
}

/// Make `room_id` notify as `choice`, or as the account's default for `None`.
///
/// # Errors
/// [`SetRoomNotifyError::UnknownRoom`] before anything is sent;
/// [`SetRoomNotifyError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.set_notify", skip_all, fields(session_id = %signed_in.session_id, room_id, ?choice))]
pub async fn set_room_notify(
    signed_in: &SignedIn,
    room_id: &str,
    choice: Option<NotifyMode>,
) -> Result<(), SetRoomNotifyError> {
    let unknown = || SetRoomNotifyError::UnknownRoom {
        room_id: room_id.to_owned(),
    };
    let id = RoomId::parse(room_id).map_err(|_| unknown())?;
    let room = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    let settings = room.client().notification_settings().await;
    match choice {
        Some(mode) => settings.set_room_notification_mode(&id, sdk_mode(mode)).await,
        None => settings.delete_user_defined_room_rules(&id).await,
    }
    .map_err(SetRoomNotifyError::Request)?;
    tracing::info!("room notifications changed");
    Ok(())
}

/// How `room` notifies, by `settings`.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn room_notify(room: &Room, settings: &NotificationSettings) -> RoomNotify {
    let chosen = settings
        .get_user_defined_room_notification_mode(room.room_id())
        .await
        .map(api_mode);
    // The push rules call a room of exactly two people one-to-one, a direct chat or not.
    let one_to_one = IsOneToOne::from(room.active_members_count() == 2);
    let encrypted = IsEncrypted::from(room.encryption_state().is_encrypted());
    let usual = settings
        .get_default_room_notification_mode(encrypted, one_to_one)
        .await;
    RoomNotify {
        chosen,
        usual: api_mode(usual),
    }
}

pub const fn sdk_mode(mode: NotifyMode) -> RoomNotificationMode {
    match mode {
        NotifyMode::All => RoomNotificationMode::AllMessages,
        NotifyMode::Mentions => RoomNotificationMode::MentionsAndKeywordsOnly,
        NotifyMode::Mute => RoomNotificationMode::Mute,
    }
}

pub const fn api_mode(mode: RoomNotificationMode) -> NotifyMode {
    match mode {
        RoomNotificationMode::AllMessages => NotifyMode::All,
        RoomNotificationMode::MentionsAndKeywordsOnly => NotifyMode::Mentions,
        RoomNotificationMode::Mute => NotifyMode::Mute,
    }
}
