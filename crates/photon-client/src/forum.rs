//! Rooms used as a forum, where each message starts a post and its thread holds the answers
//! (spec 021 B90).
//!
//! Matrix has no such rooms, so a state event of our own, under an empty state key, says it.
//! The room's power levels say who may write it. Other clients ignore it, and show the same
//! messages and threads as in any room.

use matrix_sdk::Room;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::sync::RoomUpdate;
use photon_matrixrtc::namespace::extension_name;
use serde::Deserialize;
use serde::Serialize;
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;

use crate::SignedIn;
use crate::ThreadsPage;
use crate::moderation::ModerationError;
use crate::moderation::room_of;
use crate::threads::ThreadsError;
use crate::threads::threads;

/// Whether a room is a forum, and its newest threads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomForum {
    pub on: bool,
    /// The account may make the room a forum, or a chat again.
    pub may_change: bool,
    /// The threads answered last; none while the room is a chat.
    pub threads: ThreadsPage,
}

/// Why it was not read.
#[derive(Debug, thiserror::Error)]
pub enum ForumError {
    #[error(transparent)]
    Room(#[from] ModerationError),
    #[error(transparent)]
    Threads(#[from] ThreadsError),
    #[error("the client stopped")]
    Closed,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Content {
    #[serde(default)]
    on: bool,
}

/// The type of the state event that makes a room a forum.
#[must_use]
pub fn forum_event_type() -> String {
    extension_name("forum")
}

/// Whether the room `room_id` is a forum, and its newest threads. With `known`, waits until
/// that differs: somebody answered in a thread, or changed what the room is.
///
/// # Errors
/// [`ForumError::Room`] and [`ForumError::Threads`] for a room this account does not know, and
/// when the homeserver does not answer the first read; [`ForumError::Closed`] when the client
/// stops while this waits.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.forum", skip_all, fields(session_id = %signed_in.session_id, room_id, waits = known.is_some()))]
pub async fn room_forum(
    signed_in: &SignedIn,
    room_id: &str,
    known: Option<RoomForum>,
) -> Result<RoomForum, ForumError> {
    let room = room_of(signed_in, room_id)?;
    // Subscribed before the read, so an answer between the two is not missed.
    let mut updates = room.client().subscribe_to_room_updates(room.room_id());
    let Some(known) = known else {
        return read(signed_in, &room).await;
    };
    if !known.on {
        // Most rooms are chats: they are asked about once, when they open.
        wait_for_news(&mut updates).await?;
    }
    loop {
        match read(signed_in, &room).await {
            Ok(now) if now != known => return Ok(now),
            Ok(_) => {}
            Err(error) => tracing::debug!(%error, "the forum was not read; waiting for more news"),
        }
        wait_for_news(&mut updates).await?;
    }
}

/// Makes the room `room_id` a forum, or a chat again.
///
/// # Errors
/// [`ModerationError::UnknownRoom`]; [`ModerationError::Request`] when the homeserver refuses,
/// as it does without the power to.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.set_forum", skip_all, fields(session_id = %signed_in.session_id, room_id, on))]
pub async fn set_forum(
    signed_in: &SignedIn,
    room_id: &str,
    on: bool,
) -> Result<(), ModerationError> {
    let room = room_of(signed_in, room_id)?;
    let content = serde_json::to_value(Content { on }).map_err(ModerationError::Unreadable)?;
    room.send_state_event_raw(&forum_event_type(), "", content)
        .await
        .map_err(ModerationError::Request)?;
    tracing::info!("what the room is changed");
    Ok(())
}

async fn read(signed_in: &SignedIn, room: &Room) -> Result<RoomForum, ForumError> {
    let on = is_forum(room).await?;
    let levels = room.power_levels_or_default().await;
    let event = StateEventType::from(forum_event_type());
    let threads = if on {
        threads(signed_in, room.room_id().as_str(), false, None).await?
    } else {
        ThreadsPage::default()
    };
    Ok(RoomForum {
        on,
        may_change: levels.user_can_send_state(room.own_user_id(), event),
        threads,
    })
}

async fn is_forum(room: &Room) -> Result<bool, ModerationError> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::from(forum_event_type()),
        String::new(),
    );
    // The SDK would try a failing homeserver for ever.
    let once = RequestConfig::new().disable_retry();
    match room.client().send(request).with_request_config(once).await {
        Ok(answer) => Ok(
            serde_json::from_str::<Content>(answer.event_or_content.get())
                .unwrap_or_default()
                .on,
        ),
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Ok(false)
        }
        Err(error) => Err(ModerationError::Request(error.into())),
    }
}

/// Waits for an update with an answer in a thread, or a change of what the room is.
async fn wait_for_news(updates: &mut Receiver<RoomUpdate>) -> Result<(), ForumError> {
    loop {
        match updates.recv().await {
            Ok(RoomUpdate::Joined { updates, .. }) => {
                if updates.timeline.events.iter().any(is_news) {
                    return Ok(());
                }
            }
            Ok(_) => {}
            // Something was missed, which may have been news.
            Err(RecvError::Lagged(_)) => return Ok(()),
            Err(RecvError::Closed) => return Err(ForumError::Closed),
        }
    }
}

fn is_news(event: &TimelineEvent) -> bool {
    /// Encrypted messages say what they relate to in the clear.
    #[derive(Deserialize)]
    struct Relates {
        #[serde(rename = "m.relates_to")]
        to: Option<Relation>,
    }
    #[derive(Deserialize)]
    struct Relation {
        rel_type: Option<String>,
    }
    let raw = event.raw();
    let kind = raw.get_field::<String>("type").ok().flatten();
    if kind.is_some_and(|kind| kind == forum_event_type()) {
        return true;
    }
    let relates = raw.get_field::<Relates>("content").ok().flatten();
    relates
        .and_then(|relates| relates.to?.rel_type)
        .is_some_and(|rel| rel == "m.thread")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use matrix_sdk::ruma::serde::Raw;
    use serde_json::json;

    use super::*;

    fn event(kind: &str, content: &serde_json::Value) -> TimelineEvent {
        let raw = Raw::new(&json!({
            "type": kind,
            "event_id": "$one",
            "sender": "@amy:x",
            "origin_server_ts": 1,
            "content": content,
        }));
        TimelineEvent::from_plaintext(raw.unwrap().cast_unchecked())
    }

    #[test]
    fn an_answer_and_a_change_of_the_room_are_news_and_a_message_is_not() {
        let answer = json!({ "m.relates_to": { "rel_type": "m.thread", "event_id": "$post" } });
        assert!(is_news(&event("m.room.message", &answer)));
        assert!(is_news(&event("m.room.encrypted", &answer)));
        assert!(is_news(&event(&forum_event_type(), &json!({ "on": true }))));
        assert!(!is_news(&event("m.room.message", &json!({ "body": "hi" }))));
        let reaction = json!({ "m.relates_to": { "rel_type": "m.annotation" } });
        assert!(!is_news(&event("m.reaction", &reaction)));
    }
}
