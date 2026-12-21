//! A message deleted while the access token has lapsed is still deleted: the send queue's
//! request is retried with the refreshed token, not failed.
//!
//! Spec 017 T058 dogfood finding 3: a redaction logged `401 M_UNKNOWN_TOKEN "Token is not
//! active"` just before the token refresh. This pins what the SDK does with that request.

// The workspace's `expect_used` ban is aimed at the shipping paths, not at assertions.
#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

use std::time::Duration;

use elementium_client::{AccountSession, AuthKind, SessionMeta, SessionSecrets, SignedIn};
use elementium_platform::fake::FakeSecretStore;
use matrix_sdk::send_queue::RoomSendQueueUpdate;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::ruma::{event_id, room_id};
use wiremock::matchers::{header, method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

const OLD_ACCESS: &str = "syt_old_access";
const OLD_REFRESH: &str = "syr_old_refresh";
const NEW_ACCESS: &str = "syt_new_access";
const NEW_REFRESH: &str = "syr_new_refresh";

fn session(homeserver: &str) -> AccountSession {
    AccountSession::new(
        SessionMeta {
            user_id: "@alice:example.org".into(),
            device_id: "REDACTDEV".into(),
            homeserver: homeserver.into(),
            auth_kind: AuthKind::Password,
            oauth_client_id: None,
        },
        SessionSecrets {
            access_token: OLD_ACCESS.into(),
            refresh_token: Some(OLD_REFRESH.into()),
            store_passphrase: vec![0xCD; 32],
        },
    )
}

#[tokio::test]
async fn a_redaction_that_meets_an_expired_token_is_retried_after_the_refresh() {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    let redact = r"^/_matrix/client/v3/rooms/.*/redact/.*";
    Mock::given(method("PUT"))
        .and(path_regex(redact))
        .and(header("authorization", format!("Bearer {OLD_ACCESS}")))
        .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
            "errcode": "M_UNKNOWN_TOKEN",
            "error": "Token is not active",
            "soft_logout": true,
        })))
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/refresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": NEW_ACCESS,
            "refresh_token": NEW_REFRESH,
            "expires_in_ms": 300_000,
        })))
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(redact))
        .and(header("authorization", format!("Bearer {NEW_ACCESS}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "event_id": "$redaction:example.org" })),
        )
        .expect(1)
        .mount(server.server())
        .await;

    let secrets = FakeSecretStore::default();
    let original = session(&server.uri());
    original.save(&secrets).await.expect("save");
    let dir = tempfile::tempdir().expect("tempdir");
    let signed_in = SignedIn::restore(original.meta.clone(), &secrets, &dir.path().to_path_buf())
        .await
        .expect("restore");
    let room = server
        .sync_joined_room(&signed_in.client, room_id!("!room:example.org"))
        .await;
    let mut updates = signed_in.client.send_queue().subscribe();

    room.send_queue()
        .redact(event_id!("$deleted:example.org").to_owned(), None)
        .await
        .expect("queued");

    let outcome = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match updates.recv().await.expect("updates").update {
                RoomSendQueueUpdate::SentEvent { event_id, .. } => break Ok(event_id),
                RoomSendQueueUpdate::SendError { error, .. } => break Err(error.to_string()),
                _ => {}
            }
        }
    })
    .await
    .expect("the redaction finished one way or the other");

    assert_eq!(
        outcome.map(|id| id.to_string()),
        Ok("$redaction:example.org".to_owned()),
        "the redaction must be sent again with the refreshed token"
    );
}

/// The call-time case: two requests meet the lapsed token at once. One refresh serves
/// both, and both are sent again.
#[tokio::test]
async fn two_requests_that_meet_an_expired_token_together_are_both_retried() {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/account/whoami"))
        .and(header("authorization", format!("Bearer {OLD_ACCESS}")))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(serde_json::json!({
                    "errcode": "M_UNKNOWN_TOKEN",
                    "error": "Token is not active",
                    "soft_logout": true,
                }))
                .set_delay(Duration::from_millis(50)),
        )
        .expect(2)
        .mount(server.server())
        .await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/refresh"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({
                    "access_token": NEW_ACCESS,
                    "refresh_token": NEW_REFRESH,
                    "expires_in_ms": 300_000,
                }))
                .set_delay(Duration::from_millis(100)),
        )
        .expect(1)
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/account/whoami"))
        .and(header("authorization", format!("Bearer {NEW_ACCESS}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "user_id": "@alice:example.org",
            "device_id": "REDACTDEV",
        })))
        .expect(2)
        .mount(server.server())
        .await;

    let secrets = FakeSecretStore::default();
    let original = session(&server.uri());
    original.save(&secrets).await.expect("save");
    let dir = tempfile::tempdir().expect("tempdir");
    let signed_in = SignedIn::restore(original.meta.clone(), &secrets, &dir.path().to_path_buf())
        .await
        .expect("restore");

    let (first, second) = tokio::join!(signed_in.client.whoami(), signed_in.client.whoami());
    first.expect("the first request is retried");
    second.expect("the second request is retried");
}
