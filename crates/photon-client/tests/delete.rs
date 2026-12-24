//! Deleting a message with its edits, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use std::time::Duration;

use common::next_batch;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::test_utils::mocks::RoomRelationsResponseTemplate;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::TimelineError;
use photon_client::TimelineHandle;
use photon_client::TimelineItem;
use photon_client::apply_diffs;

/// A room with Alice's message `$1`, which was edited if `edited`, on a homeserver that
/// deletes `$1`.
async fn opened(server: &MatrixMockServer, edited: bool) -> TimelineHandle {
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new().room(room_id).sender(alice());
    let mut joined = JoinedRoomBuilder::new(room_id)
        .add_timeline_event(f.text_msg("one").event_id(event_id!("$1")));
    if edited {
        let new = RoomMessageEventContentWithoutRelation::text_plain("two");
        let edit = f.text_msg("* two").edit(event_id!("$1"), new);
        joined = joined.add_timeline_event(edit.event_id(event_id!("$first")));
    }
    let room = server.sync_room(&client, joined).await;
    server
        .mock_room_redact()
        .match_event_id(event_id!("$1"))
        .ok(event_id!("$gone"))
        .mock_once()
        .mount()
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    while !items.iter().any(|item: &TimelineItem| {
        matches!(&item.body, ItemBody::Event(event) if event.edited == edited)
    }) {
        apply_diffs(&mut items, next_batch(&mut handle.updates).await).expect("fits");
    }
    handle
}

fn alice() -> &'static UserId {
    user_id!("@alice:example.org")
}

/// Deletes go out like messages, one after another, after the call has ended.
async fn wait_for_deletes(server: &MatrixMockServer, count: usize) {
    for _ in 0..500 {
        let asked = server.server().received_requests().await.unwrap_or_default();
        let deletes = asked.iter().filter(|one| one.url.path().contains("/redact/"));
        if deletes.count() >= count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The homeserver knows two edits of Alice's, on two pages, and one that is not hers.
async fn knows_edits(server: &MatrixMockServer) {
    let f = EventFactory::new().room(room_id!("!room:example.org"));
    let edit = |id: &EventId, by: &UserId| {
        let new = RoomMessageEventContentWithoutRelation::text_plain("two");
        f.text_msg("* two")
            .edit(event_id!("$1"), new)
            .sender(by)
            .event_id(id)
            .into_raw_timeline()
    };
    server
        .mock_room_relations()
        .match_from("more")
        .ok(RoomRelationsResponseTemplate::default().events(vec![edit(event_id!("$first"), alice())]))
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_relations()
        .match_target_event(event_id!("$1").to_owned())
        .ok(RoomRelationsResponseTemplate::default()
            .events(vec![
                edit(event_id!("$forged"), user_id!("@mallory:example.org")),
                edit(event_id!("$second"), alice()),
            ])
            .next_batch("more"))
        .up_to_n_times(1)
        .mount()
        .await;
}

#[tokio::test]
async fn every_edit_by_its_sender_goes_with_the_message() {
    let server = MatrixMockServer::new().await;
    let handle = opened(&server, true).await;
    knows_edits(&server).await;
    for edit in [event_id!("$first"), event_id!("$second")] {
        server
            .mock_room_redact()
            .match_event_id(edit)
            .ok(event_id!("$gone_too"))
            .mock_once()
            .mount()
            .await;
    }
    server
        .mock_room_redact()
        .match_event_id(event_id!("$forged"))
        .ok(event_id!("$never"))
        .never()
        .mount()
        .await;

    let deleted = handle.sender().redact("$1", Some("a mistake")).await;

    assert!(deleted.is_ok(), "{deleted:?}");
    wait_for_deletes(&server, 3).await;
}

#[tokio::test]
async fn without_the_homeservers_list_the_edits_seen_here_go() {
    let server = MatrixMockServer::new().await;
    let handle = opened(&server, true).await;
    server
        .mock_room_relations()
        .error_unrecognized()
        .mount()
        .await;
    server
        .mock_room_redact()
        .match_event_id(event_id!("$first"))
        .ok(event_id!("$gone_too"))
        .mock_once()
        .mount()
        .await;

    let deleted = handle.sender().redact("$1", None).await;

    assert!(
        matches!(deleted, Err(TimelineError::EditsLeft { .. })),
        "there may be more: {deleted:?}"
    );
    wait_for_deletes(&server, 2).await;
}

#[tokio::test]
async fn a_homeserver_that_cannot_list_edits_does_not_matter_for_a_message_without_any() {
    let server = MatrixMockServer::new().await;
    let handle = opened(&server, false).await;
    server
        .mock_room_relations()
        .error_unrecognized()
        .mount()
        .await;

    let deleted = handle.sender().redact("$1", None).await;

    assert!(deleted.is_ok(), "{deleted:?}");
    wait_for_deletes(&server, 1).await;
}
