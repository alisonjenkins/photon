//! A chat bridged from another network: its bot is no person, so the chat stays one between two.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{RoomId, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::{
    CallIntent, PasswordCredentials, SignedIn, announce_call, room_bots, room_details,
    sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const BOT: &str = "@whatsappbot:example.org";

fn room() -> &'static RoomId {
    room_id!("!bridged:example.org")
}

fn state(kind: &str, key: &str, content: &Value) -> Raw<AnySyncStateEvent> {
    Raw::new(&json!({
        "type": kind,
        "state_key": key,
        "event_id": format!("${kind}{}", key.trim_start_matches('@')),
        "sender": BOT,
        "origin_server_ts": 1,
        "content": content,
    }))
    .expect("an event")
    .cast_unchecked()
}

/// Alice in a room with Bob from the other network and the bridge's bot, which the room names as
/// one if `named`.
async fn in_the_chat(store: &std::path::PathBuf, named: bool) -> (MatrixMockServer, SignedIn) {
    let server = homeserver::password_homeserver("syt_bots", "BOTSDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        store,
    )
    .await
    .expect("sign in");
    let mut chat = JoinedRoomBuilder::new(room());
    for user in ["@alice:example.org", "@whatsapp_bob:example.org", BOT] {
        let joined = json!({"membership": "join"});
        chat = chat.add_state_event(state("m.room.member", user, &joined));
    }
    if named {
        let bots = json!({"service_members": [BOT, "@gone:example.org", "@alice:example.org"]});
        chat = chat.add_state_event(state("io.element.functional_members", "", &bots));
    }
    let chat = chat.set_room_summary(json!({
        "m.joined_member_count": 3,
        "m.invited_member_count": 0,
    }));
    server.sync_room(&session.client, chat).await;
    let not_encrypted = json!({"errcode": "M_NOT_FOUND", "error": "No such state"});
    Mock::given(method("GET"))
        .and(path_regex("/rooms/.*/state/m.room.encryption/"))
        .respond_with(ResponseTemplate::new(404).set_body_json(not_encrypted))
        .mount(server.server())
        .await;
    (server, session)
}

/// Announce a call in the chat, which the homeserver takes only as a `kind`.
async fn announced_as(server: &MatrixMockServer, session: &SignedIn, kind: &str) {
    Mock::given(method("GET"))
        .and(path_regex(
            "/rooms/.*/state/org.matrix.msc3401.call.member/.*",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"type": "org.matrix.msc3401.call.member", "event_id": "$member"}),
        ))
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex("/rooms/.*/send/.*rtc.notification/"))
        .and(body_partial_json(json!({"notification_type": kind})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$sent"})))
        .expect(1)
        .mount(server.server())
        .await;
    announce_call(session, room().as_str(), CallIntent::Audio)
        .await
        .expect("announced");
}

#[tokio::test]
async fn a_bridges_bot_is_counted_apart_and_a_call_still_rings() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = in_the_chat(&dir.path().join("store"), true).await;
    let id = room().as_str();
    assert_eq!(room_bots(&session, id).await, [BOT]);
    let details = room_details(&session, id, None).await.expect("known");
    assert_eq!((details.people, details.bots), (2, 1));
    announced_as(&server, &session, "ring").await;
}

#[tokio::test]
async fn a_third_member_the_room_does_not_name_a_bot_is_a_person() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = in_the_chat(&dir.path().join("store"), false).await;
    let id = room().as_str();
    assert!(room_bots(&session, id).await.is_empty());
    let details = room_details(&session, id, None).await.expect("known");
    assert_eq!((details.people, details.bots), (3, 0));
    announced_as(&server, &session, "notification").await;
}

#[tokio::test]
async fn a_room_the_account_is_not_in_has_no_bots() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_server, session) = in_the_chat(&dir.path().join("store"), true).await;
    assert!(room_bots(&session, "!other:example.org").await.is_empty());
    assert!(room_bots(&session, "nonsense").await.is_empty());
}
