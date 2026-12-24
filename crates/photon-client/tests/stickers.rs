//! Stickers, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::room::ImageInfo;
use matrix_sdk::ruma::mxc_uri;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::TimelineHandle;
use photon_client::apply_diffs;

/// The sticker "wave", sent with `info`, as it comes.
async fn received(info: ImageInfo) -> ItemContent {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let picture = mxc_uri!("mxc://example.org/wave");
    let sticker = f.sticker("wave", info, picture.to_owned());
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(sticker.event_id(event_id!("$1"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    loop {
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
        let found = items.iter().find_map(|item| match &item.body {
            ItemBody::Event(event) => Some(event.content.clone()),
            _ => None,
        });
        if let Some(content) = found {
            return content;
        }
    }
}

#[tokio::test]
async fn a_sticker_comes_with_its_words_and_its_picture() {
    assert_eq!(
        received(ImageInfo::new()).await,
        ItemContent::Sticker {
            body: "wave".to_owned(),
            media: Media::plain("mxc://example.org/wave"),
            moves: false,
        }
    );
}

#[tokio::test]
async fn a_sticker_of_a_kind_that_can_move_may_unless_its_sender_says_not() {
    for (kind, said, expected) in [
        ("image/webp", None, true),
        ("image/webp", Some(false), false),
        ("image/png", None, false),
        ("image/png", Some(true), true),
    ] {
        let mut info = ImageInfo::new();
        info.mimetype = Some(kind.to_owned());
        info.is_animated = said;
        let shown = received(info).await;
        assert!(
            matches!(shown, ItemContent::Sticker { moves, .. } if moves == expected),
            "{kind}, {said:?}"
        );
    }
}
