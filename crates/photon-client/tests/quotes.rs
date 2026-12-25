//! What a reply shows of a message that the timeline does not hold, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::Client;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk_test::event_factory::EventBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::ReplyQuote;
use photon_client::TimelineHandle;
use photon_client::TimelineItem;
use photon_client::apply_diffs;

/// The quote of the one reply among `items`.
fn quote(items: &[TimelineItem]) -> Option<ReplyQuote> {
    items.iter().find_map(|item| match &item.body {
        ItemBody::Event(event) => event.in_reply_to.clone(),
        _ => None,
    })
}

/// Bob's reply to Alice's message from further back, in a room just opened. The homeserver
/// expects to be asked for that message `asked` times.
async fn reply_to_an_old_message(server: &MatrixMockServer, client: &Client, asked: u64) -> TimelineHandle {
    let (alice, bob) = (user_id!("@alice:example.org"), user_id!("@bob:example.org"));
    let room_id = room_id!("!room:example.org");
    let old = event_id!("$old");
    let f = EventFactory::new().room(room_id);
    server
        .mock_room_event()
        .match_event_id()
        .ok(f.text_msg("lunch?").sender(alice).event_id(old).into())
        .expect(asked)
        .mount()
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    let reply = f.text_msg("yes").sender(bob).reply_to(old);
    let room = server
        .sync_room(
            client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(reply.event_id(event_id!("$reply"))),
        )
        .await;
    TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens")
}

/// Follow the timeline until its reply shows what it answers, or for `ms` milliseconds.
async fn shown(handle: &mut TimelineHandle, ms: u64) -> Option<ReplyQuote> {
    let mut items = Vec::new();
    let wait = std::time::Duration::from_millis(ms);
    let _ = tokio::time::timeout(wait, async {
        while quote(&items).is_none_or(|quote| quote.quoted.is_none()) {
            let batch = common::next_batch(&mut handle.updates).await;
            apply_diffs(&mut items, batch).expect("diffs fit");
        }
    })
    .await;
    quote(&items)
}

#[tokio::test]
async fn a_reply_to_an_old_message_shows_what_it_answers() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let mut handle = reply_to_an_old_message(&server, &client, 2).await;

    let quoted = shown(&mut handle, 5_000).await.expect("a reply").quoted;
    let quoted = quoted.expect("the old message was fetched");

    assert_eq!(quoted.sender.user_id, "@alice:example.org");
    assert!(
        matches!(&quoted.content, ItemContent::Text { body, .. } if body == "lunch?"),
        "{:?}",
        quoted.content
    );
}

#[tokio::test]
async fn a_reply_shows_no_words_of_someone_ignored() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let ignored = serde_json::json!({
        "type": "m.ignored_user_list",
        "content": { "ignored_users": { "@alice:example.org": {} } },
    });
    server
        .mock_sync()
        .ok_and_run(&client, |sync| {
            sync.add_custom_global_account_data(ignored);
        })
        .await;
    let mut handle = reply_to_an_old_message(&server, &client, 1).await;

    let quote = shown(&mut handle, 500).await.expect("a reply");

    assert_eq!(quote.quoted, None);
}

/// Alice's message `$old` that says `body`, sent without encryption.
fn in_clear(body: &str) -> EventBuilder<RoomMessageEventContent> {
    let old: &EventId = event_id!("$old");
    let room: &RoomId = room_id!("!room:example.org");
    let f = EventFactory::new().room(room);
    f.text_msg(body).sender(user_id!("@alice:example.org")).event_id(old)
}

/// An encrypted room just opened, with Bob's reply to Alice's message after those in `before`.
async fn encrypted_room(
    server: &MatrixMockServer,
    client: &Client,
    before: Option<EventBuilder<RoomMessageEventContent>>,
) -> TimelineHandle {
    let room_id = room_id!("!room:example.org");
    server.mock_room_state_encryption().encrypted().mount().await;
    let f = EventFactory::new().room(room_id).sender(user_id!("@bob:example.org"));
    let reply = f.text_msg("yes").reply_to(event_id!("$old"));
    let events = before.map(Into::into).into_iter();
    let events = events.chain([reply.event_id(event_id!("$reply")).into()]);
    let joined = JoinedRoomBuilder::new(room_id).add_timeline_bulk(events);
    let room = server.sync_room(client, joined).await;
    TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens")
}

#[tokio::test]
async fn a_reply_says_that_what_it_answers_was_not_encrypted() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let old = in_clear("lunch?").into();
    server.mock_room_event().match_event_id().ok(old).mount().await;
    let mut handle = encrypted_room(&server, &client, None).await;

    let quoted = shown(&mut handle, 5_000).await.expect("a reply").quoted;

    assert_eq!(quoted.expect("it was fetched").decryption, Decryption::SentInClear);
}

#[tokio::test]
async fn so_does_one_whose_answered_message_is_loaded() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let mut handle = encrypted_room(&server, &client, Some(in_clear("lunch?"))).await;

    let quoted = shown(&mut handle, 5_000).await.expect("a reply").quoted;

    assert_eq!(quoted.expect("it is loaded").decryption, Decryption::SentInClear);
}

#[tokio::test]
async fn a_message_that_changes_between_two_requests_is_not_shown() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    for (body, times) in [("lunch?", 1), ("dinner?", 1)] {
        let old = in_clear(body).into();
        let mock = server.mock_room_event().match_event_id().ok(old);
        mock.up_to_n_times(times).expect(times).mount().await;
    }
    let mut handle = encrypted_room(&server, &client, None).await;

    let quote = shown(&mut handle, 500).await.expect("a reply");

    assert_eq!(quote.quoted, None);
}
