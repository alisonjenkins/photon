//! A message row names its sender's picture by the key a GUI fetches it with, once the
//! sender's profile has one. Pure functions, no port and no GUI.
#![allow(clippy::indexing_slicing)]

use photon_client::{
    Decryption, EventItem, EventRef, ItemBody, ItemContent, Media, SendState, Sender, TimelineItem,
};
use photon_core::present::rows;

fn said(id: &str, avatar: Option<Media>) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("${id}"),
            },
            sender: Sender {
                avatar,
                user_id: "@alice:example.org".to_owned(),
                display_name: Some("Alice".to_owned()),
            },
            timestamp_ms: 1_700_000_000_000,
            content: ItemContent::Text {
                body: "hello".to_owned(),
            },
            decryption: Decryption::Plain,
            send_state: Some(SendState::Sent),
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
            formatted: None,
            readers: Vec::new(),
            mentions: Vec::new(),
        })),
    }
}

#[test]
fn a_sender_with_a_picture_is_drawn_with_it() {
    let shown = rows(&[said("a", Some(Media::plain("mxc://example.org/alice")))]);
    assert_eq!(shown[0].avatar.as_deref(), Some("mxc://example.org/alice"));
}

#[test]
fn a_sender_without_a_picture_has_none() {
    let shown = rows(&[said("a", None)]);
    assert_eq!(shown[0].avatar, None);
}
