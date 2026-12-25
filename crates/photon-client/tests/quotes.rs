//! What a reply shows of a message that the timeline does not hold, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::Client;
use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::AnyGlobalAccountDataEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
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
    let ignored: Raw<AnyGlobalAccountDataEvent> =
        Raw::from_json(serde_json::value::to_raw_value(&ignored).expect("json"));
    server
        .mock_sync()
        .ok_and_run(&client, |sync| {
            sync.add_custom_global_account_data(serde_json::to_value(&ignored).expect("json"));
        })
        .await;
    let mut handle = reply_to_an_old_message(&server, &client, 1).await;

    let quote = shown(&mut handle, 500).await.expect("a reply");

    assert_eq!(quote.quoted, None);
}
