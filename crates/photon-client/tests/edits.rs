//! Reading what a message said before, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::test_utils::mocks::RoomRelationsResponseTemplate;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::TimelineError;
use photon_client::TimelineHandle;

#[tokio::test]
async fn every_version_by_the_sender_is_listed_newest_first() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let room = server.sync_joined_room(&client, room_id).await;
    let alice = user_id!("@alice:example.org");
    let f = EventFactory::new().room(room_id);
    let message = event_id!("$1");
    let edit = |by, words: &str, at: u64| {
        let new = RoomMessageEventContentWithoutRelation::text_plain(words);
        f.text_msg(format!("* {words}"))
            .edit(message, new)
            .sender(by)
            .server_ts(at)
            .into_raw_timeline()
    };
    server
        .mock_room_event()
        .match_event_id()
        .ok(f
            .text_msg("one")
            .sender(alice)
            .server_ts(1)
            .event_id(message)
            .into_event())
        .mount()
        .await;
    server
        .mock_room_relations()
        .match_from("more")
        .ok(RoomRelationsResponseTemplate::default().events(vec![edit(alice, "two", 2)]))
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_relations()
        .match_target_event(message.to_owned())
        .ok(RoomRelationsResponseTemplate::default()
            .events(vec![
                edit(user_id!("@mallory:example.org"), "forged", 4),
                edit(alice, "three", 3),
            ])
            .next_batch("more"))
        .up_to_n_times(1)
        .mount()
        .await;

    let sender = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens")
        .sender();
    let versions = sender.edits("$1").await.expect("they are read");
    let said: Vec<_> = versions
        .iter()
        .map(|version| (version.timestamp_ms, version.body.as_deref()))
        .collect();
    assert_eq!(
        said,
        [(3, Some("three")), (2, Some("two")), (1, Some("one"))]
    );
    let malformed = sender.edits("1").await;
    assert!(matches!(malformed, Err(TimelineError::InvalidEventId { .. })));
}
