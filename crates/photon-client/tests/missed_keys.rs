//! What the key backup does not have is not asked for each time a room opens.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod common;

use std::time::Duration;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::AccountSession;
use photon_client::AuthKind;
use photon_client::CorrelationId;
use photon_client::MissedKeys;
use photon_client::PushRules;
use photon_client::Replies;
use photon_client::SessionMeta;
use photon_client::SessionSecrets;
use photon_client::SignedIn;
use photon_client::TimelineHandle;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

/// How often the backup was asked for the key of one session.
async fn asked(server: &MatrixMockServer) -> usize {
    let requests = server.server().received_requests().await;
    let requests = requests.expect("requests are recorded");
    let of_keys = requests
        .iter()
        .filter(|request| request.url.path().ends_with("/SESSION"));
    of_keys.count()
}

/// How often the backup is asked when a room with a message it has no key for opens three times,
/// and the backup answers `status` and `code`.
async fn asked_over_three_visits(status: u16, code: &str) -> usize {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let client = server.client_builder().build().await;
    server.mock_room_keys_version().none().mount().await;
    server.mock_add_room_keys_version().ok().mount().await;
    Mock::given(method("GET"))
        .and(path_regex("/room_keys/keys/.*/SESSION$"))
        .respond_with(
            ResponseTemplate::new(status).set_body_json(json!({ "errcode": code, "error": "no" })),
        )
        .mount(server.server())
        .await;
    client
        .encryption()
        .backups()
        .create()
        .await
        .expect("a backup");
    let id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(id)
        .sender(user_id!("@alice:example.org"));
    let message = f
        .encrypted("ciphertext", "senderkey", "DEVICE", "SESSION")
        .event_id(event_id!("$1"));
    let room = JoinedRoomBuilder::new(id)
        .add_state_event(f.room_encryption())
        .add_timeline_event(message);
    server.sync_room(&client, room).await;
    let account = SignedIn {
        session: AccountSession::new(
            SessionMeta {
                user_id: "@example:localhost".into(),
                device_id: "DEVICEID".into(),
                homeserver: "https://example.org".into(),
                auth_kind: AuthKind::Password,
                oauth_client_id: None,
            },
            SessionSecrets {
                access_token: "token".into(),
                refresh_token: None,
                store_passphrase: Vec::new(),
            },
        ),
        client,
        session_id: CorrelationId::new(),
        missed_keys: MissedKeys::default(),
        push_rules: PushRules::default(),
    };
    for _ in 0..3 {
        let opened = TimelineHandle::open_by_id(
            &account,
            id.as_str(),
            &account.session_id,
            Replies::InTheirThreads,
        );
        let _handle = opened.await.expect("opens");
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    asked(&server).await
}

#[tokio::test]
async fn a_key_the_backup_lacks_is_asked_for_once_however_often_the_room_opens() {
    assert_eq!(asked_over_three_visits(404, "M_NOT_FOUND").await, 1);
}

#[tokio::test]
async fn a_request_that_failed_is_made_again_at_the_next_visit() {
    assert_eq!(asked_over_three_visits(403, "M_FORBIDDEN").await, 3);
}
