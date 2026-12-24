//! Starting a direct message: refused for the account's own id, and a refused room creation is
//! reported rather than handed back as a room.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use photon_client::{
    PasswordCredentials, SignedIn, StartDmError, sign_in_with_password, start_dm, start_group_dm,
};
use photon_platform::fake::FakeSecretStore;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

async fn signed_in(server: &MatrixMockServer, store: &std::path::PathBuf) -> SignedIn {
    sign_in_with_password(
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
    .expect("sign in")
}

#[tokio::test]
async fn a_dm_with_yourself_is_refused() {
    let server = homeserver::password_homeserver("syt_dm_access", "DMDEV").await;
    let dir = tempfile::tempdir().expect("tempdir");
    let session = signed_in(&server, &dir.path().join("store")).await;

    let error = start_dm(&session, homeserver::USER_ID)
        .await
        .expect_err("own id");

    assert!(matches!(error, StartDmError::OwnUserId), "{error:?}");
}

#[tokio::test]
async fn a_refused_room_creation_is_reported() {
    let server = homeserver::password_homeserver("syt_dm_access", "DMDEV").await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/createRoom"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "You are not allowed to create rooms",
        })))
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let session = signed_in(&server, &dir.path().join("store")).await;

    let error = start_dm(&session, "@bob:example.org")
        .await
        .expect_err("refused");

    assert!(matches!(error, StartDmError::Request { .. }), "{error:?}");
}

#[tokio::test]
async fn a_chat_with_several_people_is_made_once_and_then_reused() {
    let server = homeserver::password_homeserver("syt_dm_access", "DMDEV").await;
    let (bob, cat) = ("@bob:example.org", "@cat:example.org");
    let room = "!both:example.org";
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/createRoom"))
        .and(body_partial_json(json!({
            "invite": [bob, cat],
            "is_direct": true,
            "preset": "trusted_private_chat",
            "initial_state": [{"type": "m.room.encryption"}],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"room_id": room})))
        .expect(1)
        .mount(server.server())
        .await;
    let direct = json!({"@bob:example.org": [room], "@cat:example.org": [room]});
    let no_data = json!({"errcode": "M_NOT_FOUND", "error": "No account data"});
    Mock::given(method("GET"))
        .and(path_regex("/account_data/m.direct$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(no_data))
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex("/account_data/m.direct$"))
        .and(body_partial_json(direct.clone()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let session = signed_in(&server, &dir.path().join("store")).await;
    let ids = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect::<Vec<_>>();

    let made = start_group_dm(&session, &ids(&[cat, bob])).await;
    assert_eq!(made.expect("made"), room);
    let own = start_group_dm(&session, &ids(&[bob, homeserver::USER_ID])).await;
    assert!(matches!(own, Err(StartDmError::OwnUserId)), "{own:?}");

    // Sync tells of the new chat.
    server
        .mock_sync()
        .ok_and_run(&session.client, |builder| {
            builder.add_custom_global_account_data(json!({"type": "m.direct", "content": direct}));
        })
        .await;
    let again = start_group_dm(&session, &ids(&[bob, cat])).await;
    assert_eq!(again.expect("reused"), room);
}
