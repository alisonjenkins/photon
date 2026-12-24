#![recursion_limit = "256"]
#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Finding the message nearest a time, over a mocked homeserver.

mod homeserver;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::EventNearError;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::event_near;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;
use wiremock::matchers::query_param;

const ROOM: &str = "!room:example.org";

async fn signed_in(server: &MatrixMockServer, store: &tempfile::TempDir) -> SignedIn {
    sign_in_with_password(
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
    .expect("sign in")
}

/// Answer a search from 1000 ms in the direction `dir`.
async fn answer(server: &MatrixMockServer, dir: &str, answer: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path_regex("/rooms/[^/]+/timestamp_to_event$"))
        .and(query_param("ts", "1000"))
        .and(query_param("dir", dir))
        .respond_with(answer)
        .expect(1)
        .mount(server.server())
        .await;
}

fn found(event: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "event_id": event, "origin_server_ts": 1 }))
}

fn nothing() -> ResponseTemplate {
    ResponseTemplate::new(404).set_body_json(json!({ "errcode": "M_NOT_FOUND", "error": "none" }))
}

#[tokio::test]
async fn the_first_event_after_the_time_is_found_without_looking_before_it() {
    let store = tempfile::tempdir().expect("temp dir");
    let server = homeserver::password_homeserver("syt_near", "NEARDEV").await;
    let session = signed_in(&server, &store).await;
    answer(&server, "f", found("$after")).await;
    let event = event_near(&session, ROOM, 1000).await.expect("found");
    assert_eq!(event, "$after");
}

#[tokio::test]
async fn with_none_after_it_the_last_before_is_found_and_with_neither_none() {
    let store = tempfile::tempdir().expect("temp dir");
    let server = homeserver::password_homeserver("syt_near", "NEARDEV").await;
    let session = signed_in(&server, &store).await;
    {
        let _after = Mock::given(method("GET"))
            .and(path_regex("/rooms/[^/]+/timestamp_to_event$"))
            .and(query_param("dir", "f"))
            .respond_with(nothing())
            .mount_as_scoped(server.server())
            .await;
        answer(&server, "b", found("$before")).await;
        let event = event_near(&session, ROOM, 1000).await.expect("found");
        assert_eq!(event, "$before");
    }

    // Now no search is answered.
    let none = event_near(&session, "!other:example.org", 5).await;
    assert!(matches!(none, Err(EventNearError::Request { .. })));
    let bad = event_near(&session, "room", 1000).await;
    assert!(matches!(bad, Err(EventNearError::InvalidRoomId { .. })));
}
