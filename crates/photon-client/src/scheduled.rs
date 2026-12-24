//! Messages to send later: keeping them until then, and sending one without its room open.
//!
//! They are kept where the drafts are ([`crate::kept_drafts`]), which the store encrypts.

use matrix_sdk::Room;
use matrix_sdk::StoreError;
use matrix_sdk::room::reply::EnforceThread;
use matrix_sdk::room::reply::Reply;
use matrix_sdk::room::reply::ReplyError;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::room::message::AddMentions;
use matrix_sdk::ruma::events::room::message::ReplyWithinThread;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::send_queue::RoomSendQueueError;

use crate::Mention;
use crate::MessageStyle;
use crate::SignedIn;
use crate::kept_drafts::keep;
use crate::kept_drafts::kept;
use crate::mentions::routed;
use crate::mentions::styled_content;

/// Where they are kept: no room has this id, as `.invalid` is no server's name.
fn place() -> &'static RoomId {
    room_id!("!scheduled:photon.invalid")
}

/// The store could not be read or written.
#[derive(Debug, thiserror::Error)]
#[error("the messages to send later could not be reached")]
pub struct KeptScheduledError(#[from] StoreError);

/// Why a message did not go to a room.
#[derive(Debug, thiserror::Error)]
pub enum SendToRoomError {
    #[error("this account is in no such room")]
    NoSuchRoom,
    #[error("the message it answers has no valid id")]
    InvalidEventId(#[source] matrix_sdk::ruma::IdParseError),
    #[error("the message it answers could not be read")]
    Answered(#[from] ReplyError),
    #[error("the message could not be queued")]
    Queue(#[from] RoomSendQueueError),
}

/// A text message for a room that need not be open.
#[derive(Clone, PartialEq, Eq)]
pub struct RoomText {
    pub room_id: String,
    pub body: String,
    /// The root of the thread it goes in, unless it is for the room itself.
    pub thread_root: Option<String>,
    /// The message it answers. Ignored in a thread.
    pub in_reply_to: Option<String>,
    pub mentions: Vec<Mention>,
    pub style: MessageStyle,
}

// What the user wrote stays out of logs.
impl std::fmt::Debug for RoomText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomText")
            .field("room_id", &self.room_id)
            .finish_non_exhaustive()
    }
}

/// What [`keep_scheduled`] last kept for this account, if anything.
///
/// # Errors
/// [`KeptScheduledError`] when the store cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "scheduled.read_kept", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn kept_scheduled(signed_in: &SignedIn) -> Result<Option<String>, KeptScheduledError> {
    Ok(kept(signed_in, place()).await?)
}

/// Keep `messages`, whatever the caller makes of the text, in place of what was kept; with
/// `None`, keep nothing.
///
/// # Errors
/// [`KeptScheduledError`] when the store cannot be written.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "scheduled.keep", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn keep_scheduled(
    signed_in: &SignedIn,
    messages: Option<String>,
) -> Result<(), KeptScheduledError> {
    Ok(keep(signed_in, place(), messages).await?)
}

/// Queue `message` to be sent to its room, open or not. The queue survives a restart, and
/// waits while there is no connection.
///
/// # Errors
/// [`SendToRoomError`] when it could not even be queued.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "scheduled.send", skip_all, fields(room_id = %message.room_id, session_id = %signed_in.session_id))]
pub async fn send_to_room(signed_in: &SignedIn, message: RoomText) -> Result<(), SendToRoomError> {
    let room = RoomId::parse(&message.room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or(SendToRoomError::NoSuchRoom)?;
    queue(&room, message).await
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn queue(room: &Room, message: RoomText) -> Result<(), SendToRoomError> {
    let mentions = routed(&room.client(), &message.mentions).await;
    let content = styled_content(&message.body, &mentions, message.style);
    let answers = match (message.thread_root, message.in_reply_to) {
        (Some(thread), _) => Some((thread, EnforceThread::Threaded(ReplyWithinThread::No))),
        (None, Some(event)) => Some((event, EnforceThread::MaybeThreaded)),
        (None, None) => None,
    };
    let content: RoomMessageEventContent = match answers {
        Some((event, enforce_thread)) => {
            let event_id = EventId::parse(event).map_err(SendToRoomError::InvalidEventId)?;
            let reply = Reply {
                event_id,
                enforce_thread,
                add_mentions: AddMentions::Yes,
            };
            room.make_reply_event(content, reply).await?
        }
        None => content.into(),
    };
    room.send_queue().send(content.into()).await?;
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a test that cannot be set up should stop, and JSON gives null for what is missing"
)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::event_id;
    use matrix_sdk::ruma::user_id;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::JoinedRoomBuilder;
    use matrix_sdk_test::event_factory::EventFactory;
    use serde_json::Value;

    use super::*;

    /// What the homeserver is sent for "hello" to a room nobody opened.
    async fn sent(thread_root: Option<&str>, in_reply_to: Option<&str>) -> Value {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let id = room_id!("!room:example.org");
        let event = || {
            EventFactory::new()
                .room(id)
                .sender(user_id!("@bob:example.org"))
                .text_msg("lunch?")
                .event_id(event_id!("$1"))
        };
        let joined = JoinedRoomBuilder::new(id).add_timeline_event(event());
        let room = server.sync_room(&client, joined).await;
        server.mock_room_state_encryption().plain().mount().await;
        server.mock_room_event().ok(event().into_event()).mount().await;
        server
            .mock_room_send()
            .ok(event_id!("$sent"))
            .mock_once()
            .mount()
            .await;
        let message = RoomText {
            room_id: id.to_string(),
            body: "hello".to_owned(),
            thread_root: thread_root.map(str::to_owned),
            in_reply_to: in_reply_to.map(str::to_owned),
            mentions: Vec::new(),
            style: MessageStyle::default(),
        };
        queue(&room, message).await.expect("it is queued");
        for _ in 0..500 {
            let asked = server.server().received_requests().await.unwrap_or_default();
            if let Some(one) = asked.iter().find(|one| one.url.path().contains("/send/")) {
                return serde_json::from_slice(&one.body).expect("content is JSON");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Value::Null
    }

    #[tokio::test]
    async fn a_message_goes_to_a_room_that_is_not_open() {
        let content = sent(None, None).await;
        assert_eq!(content["body"], "hello");
        assert_eq!(content["m.relates_to"], Value::Null);
    }

    #[tokio::test]
    async fn an_answer_names_what_it_answers_and_whom() {
        let content = sent(None, Some("$1")).await;
        assert_eq!(content["m.relates_to"]["m.in_reply_to"]["event_id"], "$1");
        assert_eq!(content["m.mentions"]["user_ids"][0], "@bob:example.org");
    }

    #[tokio::test]
    async fn a_thread_message_stays_in_its_thread_and_tells_nobody_apart() {
        let content = sent(Some("$1"), None).await;
        assert_eq!(content["m.relates_to"]["rel_type"], "m.thread");
        assert_eq!(content["m.relates_to"]["event_id"], "$1");
        assert_eq!(content["m.relates_to"]["is_falling_back"], true);
        assert_eq!(content["m.mentions"], serde_json::json!({}));
    }
}
