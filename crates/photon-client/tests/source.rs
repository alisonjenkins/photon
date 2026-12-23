//! Reading a message's source, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::TimelineError;
use photon_client::TimelineHandle;
use photon_client::apply_diffs;

#[tokio::test]
async fn an_edited_message_has_its_first_source_and_its_newest() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let message = event_id!("$1");
    let after = RoomMessageEventContentWithoutRelation::text_plain("after");
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("before").event_id(message))
                .add_timeline_event(f.text_msg("* after").edit(message, after)),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    let edited = |item: &photon_client::TimelineItem| {
        matches!(&item.body, ItemBody::Event(event) if event.edited)
    };
    while !items.iter().any(edited) {
        // Ends the test when no more updates come.
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
    }

    let source = handle.sender().source("$1").await.expect("it has one");
    assert!(source.original.contains("\n    \"body\": \"before\""));
    assert!(source.edit.expect("its edit").contains("\"* after\""));
    let none = handle.sender().source("$nowhere").await;
    assert!(matches!(none, Err(TimelineError::NoSource { .. })));
}
