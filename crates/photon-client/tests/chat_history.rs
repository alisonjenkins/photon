#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Reading what was said in a room back through its history, for an export.

mod homeserver;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::test_utils::mocks::RoomMessagesResponseTemplate;
use photon_client::ChatHistoryError;
use photon_client::Decryption;
use photon_client::ItemContent;
use photon_client::PasswordCredentials;
use photon_client::Said;
use photon_client::SignedIn;
use photon_client::chat_history;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;

const ROOM: &str = "!chat:example.org";

/// Alice signed in, in [`ROOM`].
async fn alice(store: &tempfile::TempDir) -> (SignedIn, MatrixMockServer) {
    let server = homeserver::password_homeserver("syt_chat", "CHATDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &store.path().join("store"),
    )
    .await
    .expect("sign in");
    server
        .sync_joined_room(&session.client, room_id!("!chat:example.org"))
        .await;
    (session, server)
}

fn event(id: &str, at: u64, content: &Value) -> Value {
    json!({
        "type": "m.room.message",
        "event_id": id,
        "sender": "@bob:example.org",
        "room_id": ROOM,
        "origin_server_ts": at,
        "content": content,
    })
}

/// Serve `events` for the part of the history that starts at `from`, once.
async fn serve(server: &MatrixMockServer, from: Option<&str>, events: Vec<Value>, end: Option<&str>) {
    let events = events
        .into_iter()
        .map(|event| serde_json::from_value(event).expect("an event"))
        .collect::<Vec<matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnyTimelineEvent>>>();
    let mut answer = RoomMessagesResponseTemplate::default().events(events);
    if let Some(end) = end {
        answer = answer.end_token(end);
    }
    let mut mock = server.mock_room_messages().expect_any_access_token();
    if let Some(from) = from {
        mock = mock.match_from(from);
    }
    mock.ok(answer).up_to_n_times(1).expect(1).mount().await;
}

fn text(words: &str) -> Value {
    json!({ "msgtype": "m.text", "body": words })
}

fn says(words: &str) -> ItemContent {
    ItemContent::Text {
        body: words.to_owned(),
    }
}

#[tokio::test]
async fn messages_and_edits_come_newest_first_with_nothing_else() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store).await;
    server
        .mock_room_state_encryption()
        .expect_any_access_token()
        .plain()
        .mount()
        .await;
    let mut edit = text("* second");
    edit["m.relates_to"] = json!({ "rel_type": "m.replace", "event_id": "$2" });
    edit["m.new_content"] = text("second");
    let mut reaction = event("$4", 40, &json!({
        "m.relates_to": { "rel_type": "m.annotation", "event_id": "$2", "key": "👍" }
    }));
    reaction["type"] = json!("m.reaction");
    let mut secret = event("$3", 90, &json!({
        "algorithm": "m.megolm.v1.aes-sha2",
        "ciphertext": "AwgAEnACgAkLmt6qF84IK++J7UDH2Za1YVchHyprqTqsg",
        "session_id": "X3lUlvLELLYxeTx4yOVu6UDpasGEVO0Jbu+QFnm0cKQ",
    }));
    secret["type"] = json!("m.room.encrypted");
    let mut deleted = event("$1", 10, &json!({}));
    deleted["unsigned"] = json!({ "redacted_because": {
        "type": "m.room.redaction", "event_id": "$r", "sender": "@bob:example.org",
        "origin_server_ts": 11, "content": {}
    }});
    let first = vec![event("$5", 50, &edit), reaction, secret];
    serve(&server, None, first, Some("older")).await;
    let second = vec![event("$2", 20, &text("first")), deleted];
    serve(&server, Some("older"), second, None).await;

    let newest = chat_history(&alice, ROOM, None).await.unwrap();
    let said: Vec<_> = newest.events.iter().map(|event| &event.said).collect();
    let edited = Said::Edit {
        of: "$2".to_owned(),
        content: says("second"),
    };
    assert_eq!(said, [&edited, &Said::Unreadable]);
    assert_eq!(newest.latest_ms, Some(90), "one odd clock must not count");

    let oldest = chat_history(&alice, ROOM, newest.next).await.unwrap();
    assert_eq!(oldest.next, None);
    assert_eq!(oldest.events.len(), 1);
    let message = &oldest.events[0];
    assert_eq!(message.said, Said::Message(says("first")));
    assert_eq!(message.event_id, "$2");
    assert_eq!(message.sender.user_id, "@bob:example.org");
    assert_eq!(message.timestamp_ms, 20);
    assert_eq!(message.decryption, Decryption::Plain);
}

#[tokio::test]
async fn a_plain_message_in_an_encrypted_room_is_told_apart() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store).await;
    server
        .mock_room_state_encryption()
        .expect_any_access_token()
        .encrypted()
        .mount()
        .await;
    serve(&server, None, vec![event("$1", 10, &text("hello"))], None).await;
    let part = chat_history(&alice, ROOM, None).await.unwrap();
    assert_eq!(part.events[0].decryption, Decryption::SentInClear);
}

#[tokio::test]
async fn a_room_nobody_knows_is_refused() {
    let store = tempfile::tempdir().unwrap();
    let (alice, _server) = alice(&store).await;
    let unknown = chat_history(&alice, "!other:example.org", None).await;
    assert!(matches!(unknown, Err(ChatHistoryError::UnknownRoom { .. })));
}
