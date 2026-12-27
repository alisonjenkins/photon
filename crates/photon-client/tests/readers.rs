//! Who has read a message, over a mocked homeserver, and private receipts.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::events::receipt::ReceiptType;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::TimelineHandle;
use photon_client::TimelineItem;
use photon_client::apply_diffs;

/// The body's readers of each message, by the name to show, oldest message first.
fn readers(items: &[TimelineItem]) -> Vec<Vec<Option<String>>> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Event(event) => Some(event),
            _ => None,
        })
        .map(|event| {
            let read = event.readers.iter();
            read.map(|reader| reader.display_name.clone()).collect()
        })
        .collect()
}

#[tokio::test]
async fn a_message_names_who_read_up_to_it_but_not_its_sender_or_this_account() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let own = client.user_id().expect("signed in").to_owned();
    let (alice, bob) = (user_id!("@alice:example.org"), user_id!("@bob:example.org"));
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new().room(room_id).sender(alice);
    // A homeserver puts everyone's receipts of one sync in one event.
    let receipts = [bob, alice, &own].into_iter().fold(f.read_receipts(), |all, user| {
        all.add(
            event_id!("$1"),
            user,
            ReceiptType::Read,
            ReceiptThread::Unthreaded,
        )
    });
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(
                    f.member(bob)
                        .membership(MembershipState::Join)
                        .display_name("Bob"),
                )
                .add_timeline_event(f.text_msg("one").event_id(event_id!("$1")))
                .add_receipt(receipts.into_event()),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    let named = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while readers(&items) != [[Some("Bob".to_owned())]] {
            let batch = common::next_batch(&mut handle.updates).await;
            apply_diffs(&mut items, batch).expect("diffs fit");
        }
    });
    let done = named.await.is_ok();
    assert!(done, "{:?}", readers(&items));
}

#[tokio::test]
async fn a_reader_who_changed_their_name_shows_with_the_new_one_from_then_on() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let bob = user_id!("@bob:example.org");
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let called = |name: &str| {
        f.member(bob)
            .membership(MembershipState::Join)
            .display_name(name)
    };
    let read = |event| {
        f.read_receipts()
            .add(event, bob, ReceiptType::Read, ReceiptThread::Unthreaded)
            .into_event()
    };
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(called("Bob"))
                .add_timeline_event(f.text_msg("one").event_id(event_id!("$1")))
                .add_timeline_event(f.text_msg("two").event_id(event_id!("$2")))
                .add_receipt(read(event_id!("$1"))),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    while readers(&items) != [vec![Some("Bob".to_owned())], vec![]] {
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
    }

    let renamed = JoinedRoomBuilder::new(room_id).add_state_event(called("Robert"));
    server.sync_room(&client, renamed).await;
    let moved = JoinedRoomBuilder::new(room_id).add_receipt(read(event_id!("$2")));
    server.sync_room(&client, moved).await;
    while readers(&items) != [vec![], vec![Some("Robert".to_owned())]] {
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
    }
}

#[tokio::test]
async fn a_private_receipt_names_nobody_publicly() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(f.text_msg("one").event_id(event_id!("$1"))),
        )
        .await;
    server
        .mock_send_read_markers()
        .ok()
        .mock_once()
        .mount()
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");

    assert!(handle.sender().mark_read(true).await.expect("sent"));

    let requests = server.server().received_requests().await;
    let sent = requests.expect("requests are recorded");
    let markers = sent
        .iter()
        .find(|request| request.url.path().ends_with("/read_markers"))
        .expect("one read_markers request");
    let body: serde_json::Value = serde_json::from_slice(&markers.body).expect("json");
    assert_eq!(body.get("m.read.private"), Some(&"$1".into()), "{body}");
    assert_eq!(body.get("m.read"), None, "{body}");
}
