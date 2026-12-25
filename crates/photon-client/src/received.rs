//! Pictures that others send, as they come.
//!
//! Only what arrives by sync and can be read then: a message whose key comes later is not told
//! of, and neither is one from an ignored person or in a room the account is not in.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::room::message::OriginalSyncRoomMessageEvent;
use matrix_sdk::ruma::events::room::message::Relation;
use matrix_sdk::{Room, RoomState};
use photon_platform::ui_wake;

use crate::Media;

/// A picture that someone else sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedPicture {
    pub event_id: String,
    /// The user id of who sent it.
    pub sender: String,
    /// When it was sent, by their homeserver: milliseconds since the Unix epoch.
    pub sent_ms: u64,
    /// Anyone can join the room it is in.
    pub public_room: bool,
    /// What the sender calls it.
    pub name: String,
    pub caption: Option<String>,
    /// How many bytes the sender says it has.
    pub size: Option<u64>,
    pub media: Media,
}

/// The [`ReceivedPicture`]s of one session. Drop it to stop listening.
pub struct ReceivedWatch {
    pictures: UnboundedReceiver<ReceivedPicture>,
    _handler: EventHandlerDropGuard,
}

impl std::fmt::Debug for ReceivedWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReceivedWatch").finish_non_exhaustive()
    }
}

impl ReceivedWatch {
    /// Listen to every room of `client`. Start it before the first sync.
    #[must_use]
    pub fn start(client: &matrix_sdk::Client) -> Self {
        let (sender, pictures) = unbounded();
        let handle =
            client.add_event_handler(move |event: OriginalSyncRoomMessageEvent, room: Room| {
                let sender = sender.clone();
                async move { heard(event, room, sender).await }
            });
        Self {
            pictures,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// The next one, or `None` when nothing is waiting. Never blocks.
    pub fn try_next(&mut self) -> Option<ReceivedPicture> {
        self.pictures.try_recv().ok()
    }
}

async fn heard(
    event: OriginalSyncRoomMessageEvent,
    room: Room,
    sender: UnboundedSender<ReceivedPicture>,
) {
    // What costs nothing to tell comes first: most messages carry none.
    let Some(picture) = picture_in(&event, room.is_public().unwrap_or(true)) else {
        return;
    };
    if event.sender == room.own_user_id()
        || room.state() != RoomState::Joined
        || room.client().is_user_ignored(&event.sender).await
    {
        return;
    }
    // The watch was dropped; its handler goes with it.
    if sender.unbounded_send(picture).is_ok() {
        ui_wake::request();
    }
}

/// The picture in `event`. An edit of a caption carries the picture again, so it has none.
fn picture_in(event: &OriginalSyncRoomMessageEvent, public_room: bool) -> Option<ReceivedPicture> {
    if matches!(event.content.relates_to, Some(Relation::Replacement(_))) {
        return None;
    }
    let MessageType::Image(image) = &event.content.msgtype else {
        return None;
    };
    Some(ReceivedPicture {
        event_id: event.event_id.to_string(),
        sender: event.sender.to_string(),
        sent_ms: event.origin_server_ts.get().into(),
        public_room,
        name: image.filename().to_owned(),
        caption: image.caption().map(ToOwned::to_owned),
        size: image.info.as_deref().and_then(|info| info.size).map(u64::from),
        media: Media::new(image.source.clone(), None),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn told(content: Value) -> Option<ReceivedPicture> {
        let event = json!({
            "type": "m.room.message",
            "event_id": "$a",
            "sender": "@bob:example.org",
            "origin_server_ts": 5,
            "content": content,
        });
        let event = serde_json::from_value(event).expect("a message");
        picture_in(&event, false)
    }

    #[test]
    fn a_picture_is_told_of_with_its_own_name() {
        let picture = told(json!({
            "msgtype": "m.image", "body": "Look", "filename": "cat.png",
            "url": "mxc://example.org/a", "info": { "size": 12 },
        }))
        .expect("a picture");
        assert_eq!((&*picture.name, picture.caption.as_deref()), ("cat.png", Some("Look")));
        assert_eq!((picture.size, picture.sent_ms), (Some(12), 5));
    }

    #[test]
    fn words_files_videos_and_edits_are_not() {
        assert_eq!(told(json!({ "msgtype": "m.text", "body": "hi" })), None);
        for kind in ["m.file", "m.video"] {
            let file = json!({ "msgtype": kind, "body": "a", "url": "mxc://example.org/a" });
            assert_eq!(told(file), None);
        }
        let picture = json!({
            "msgtype": "m.image", "body": "cat.png", "url": "mxc://example.org/a",
        });
        let edit = json!({
            "msgtype": "m.image", "body": "cat.png", "url": "mxc://example.org/a",
            "m.new_content": picture,
            "m.relates_to": { "rel_type": "m.replace", "event_id": "$b" },
        });
        assert_eq!(told(edit), None);
    }
}
