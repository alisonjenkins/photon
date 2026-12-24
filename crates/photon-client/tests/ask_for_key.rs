//! Asking again for the key of a message, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::KeyAsked;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::TimelineError;
use photon_client::ask_for_key;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

const ROOM: &str = "!room:example.org";

async fn signed_in(dir: &tempfile::TempDir) -> (MatrixMockServer, SignedIn) {
    let server = homeserver::password_homeserver("syt_access", "HERE").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect("sign in");
    server
        .sync_room(
            &session.client,
            JoinedRoomBuilder::new(room_id!("!room:example.org")),
        )
        .await;
    Mock::given(method("GET"))
        .and(path_regex("/event/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "content": {
                "algorithm": "m.megolm.v1.aes-sha2",
                "ciphertext": "AwgA",
                "session_id": "SESSION",
            },
            "event_id": event_id!("$locked"),
            "origin_server_ts": 1_000,
            "sender": "@bob:example.org",
            "room_id": ROOM,
            "type": "m.room.encrypted",
        })))
        .mount(server.server())
        .await;
    (server, session)
}

async fn to_device(server: &MatrixMockServer, status: u16) {
    Mock::given(method("PUT"))
        .and(path_regex("/sendToDevice/m.room_key_request/"))
        .respond_with(ResponseTemplate::new(status).set_body_json(json!({})))
        .mount(server.server())
        .await;
}

#[tokio::test]
async fn without_a_backup_every_other_session_is_asked_each_time_anew() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    to_device(&server, 200).await;
    for _ in 0..2 {
        let asked = ask_for_key(&session, ROOM, "$locked").await;
        assert_eq!(asked.expect("asked"), KeyAsked::Asked);
    }

    let requests = server.server().received_requests().await.expect("recorded");
    let asked: Vec<Value> = requests
        .iter()
        .filter(|request| request.url.path().contains("/sendToDevice/"))
        .map(|request| request.body_json().expect("json"))
        .collect();
    let content = |request: &Value| {
        request
            .pointer("/messages/@alice:example.org/*")
            .cloned()
            .expect("sent to every session of the account")
    };
    let [first, second] = asked.as_slice() else {
        panic!("asked twice: {asked:?}");
    };
    let (first, second) = (content(first), content(second));
    assert_eq!(first.get("action"), Some(&json!("request")));
    assert_eq!(first.get("requesting_device_id"), Some(&json!("HERE")));
    assert_eq!(
        first.get("body"),
        Some(&json!({
            "algorithm": "m.megolm.v1.aes-sha2",
            "room_id": ROOM,
            "session_id": "SESSION",
        }))
    );
    // A session answers a request it has seen before only once.
    assert_ne!(first.get("request_id"), second.get("request_id"));
}

#[tokio::test]
async fn a_request_that_does_not_go_out_is_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    to_device(&server, 403).await;
    let asked = ask_for_key(&session, ROOM, "$locked").await;
    assert!(
        matches!(asked, Err(TimelineError::AskForKey { .. })),
        "{asked:?}"
    );
}
