//! The account's sessions against the mock homeserver: listing, renaming, and each way a
//! homeserver has one signed out.

#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use homeserver::USER_ID;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{
    AuthKind, DeviceSignOut, DeviceTrust, DevicesError, PasswordCredentials, SignedIn,
    account_devices, rename_device, sign_in_with_password, sign_out_devices,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, Request, ResponseTemplate};

const DELETE: &str = "/_matrix/client/v3/delete_devices";
const PASSWORD: &str = "hunter2";

async fn signed_in(dir: &tempfile::TempDir) -> (MatrixMockServer, SignedIn) {
    let server = homeserver::password_homeserver("syt_access", "HERE").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: PASSWORD,
        },
        "Photon",
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect("sign in");
    (server, session)
}

/// Ask for one of `flows` before deleting, and take only [`PASSWORD`] for it.
async fn wants(server: &MatrixMockServer, flows: Value) {
    Mock::given(method("POST"))
        .and(path(DELETE))
        .respond_with(move |request: &Request| {
            let body: Value = request.body_json().expect("json");
            let given = body.pointer("/auth/password").and_then(Value::as_str);
            if given == Some(PASSWORD) {
                return ResponseTemplate::new(200).set_body_json(json!({}));
            }
            let mut wanted = json!({ "flows": flows, "params": {}, "session": "uia" });
            if let (Some(wanted), Some(_)) = (wanted.as_object_mut(), given) {
                wanted.insert("errcode".into(), json!("M_FORBIDDEN"));
                wanted.insert("error".into(), json!("Invalid password"));
            }
            ResponseTemplate::new(401).set_body_json(wanted)
        })
        .mount(server.server())
        .await;
}

fn old() -> String {
    "OLD".to_owned()
}

fn password_flow() -> Value {
    json!([{ "stages": ["m.login.password"] }])
}

#[tokio::test]
async fn the_list_holds_what_the_homeserver_says_and_marks_this_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/devices"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "devices": [
            { "device_id": "HERE", "display_name": "Photon" },
            { "device_id": "OLD", "display_name": " ", "last_seen_ip": "192.0.2.7", "last_seen_ts": 1_000 },
        ]})))
        .mount(server.server())
        .await;

    let devices = account_devices(&session).await.expect("the list");
    let [here, old] = devices.as_slice() else {
        panic!("two sessions: {devices:?}");
    };
    assert!(here.current && !old.current);
    assert_eq!(here.name.as_deref(), Some("Photon"));
    // Its keys are here, but no identity of the account has signed them.
    assert_eq!(here.trust, DeviceTrust::Unverified);
    assert_eq!(old.name, None, "a blank name is no name");
    assert_eq!(old.last_seen_ms, Some(1_000));
    assert_eq!(old.last_seen_ip.as_deref(), Some("192.0.2.7"));
    assert_eq!(old.trust, DeviceTrust::NoKeys);
}

#[tokio::test]
async fn a_rename_sends_the_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    Mock::given(method("PUT"))
        .and(path("/_matrix/client/v3/devices/OLD"))
        .and(body_partial_json(json!({ "display_name": "Phone" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;
    rename_device(&session, "OLD", "Phone")
        .await
        .expect("renamed");
}

#[tokio::test]
async fn a_password_server_asks_for_it_and_takes_only_the_right_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    wants(&server, password_flow()).await;

    let both = ["OLD".to_owned(), "OLDER".to_owned()];
    let end = |password| sign_out_devices(&session, &both, password);
    assert_eq!(
        end(None).await.expect("asked"),
        DeviceSignOut::NeedsPassword
    );
    assert_eq!(
        end(Some("wrong")).await.expect("asked"),
        DeviceSignOut::WrongPassword
    );
    assert_eq!(
        end(Some(PASSWORD)).await.expect("done"),
        DeviceSignOut::Done
    );

    let requests = server.server().received_requests().await.expect("recorded");
    let last: Value = requests
        .iter()
        .rfind(|request| request.url.path() == DELETE)
        .expect("a delete")
        .body_json()
        .expect("json");
    assert_eq!(last.get("devices"), Some(&json!(["OLD", "OLDER"])));
    assert_eq!(last.pointer("/auth/session"), Some(&json!("uia")));
    assert_eq!(last.pointer("/auth/identifier/user"), Some(&json!(USER_ID)));
}

#[tokio::test]
async fn a_server_that_wants_another_proof_is_not_sent_the_password() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    wants(&server, json!([{ "stages": ["m.login.sso"] }])).await;
    let end = sign_out_devices(&session, &[old()], Some(PASSWORD)).await;
    assert_eq!(end.expect("answered"), DeviceSignOut::NotOffered);
}

#[tokio::test]
async fn an_account_from_the_web_sign_in_goes_to_the_servers_page() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, mut session) = signed_in(&dir).await;
    server.oauth().mock_server_metadata().ok().mount().await;
    session.session.meta.auth_kind = AuthKind::Oidc;

    let end = sign_out_devices(&session, &[old()], None).await;
    let page = format!(
        "{}/account?action=org.matrix.session_end&device_id=OLD",
        server.uri()
    );
    assert_eq!(end.expect("answered"), DeviceSignOut::OnWebsite(page));

    // The page about one session is no use for two; the list of them is.
    let end = sign_out_devices(&session, &[old(), "OLDER".to_owned()], None).await;
    let page = format!(
        "{}/account?action=org.matrix.sessions_list",
        server.uri()
    );
    assert_eq!(end.expect("answered"), DeviceSignOut::OnWebsite(page));
    let requests = server.server().received_requests().await.expect("recorded");
    assert!(!requests.iter().any(|request| request.url.path() == DELETE));
}

#[tokio::test]
async fn a_refusal_is_an_error_unless_the_server_names_its_page() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    Mock::given(method("POST"))
        .and(path(DELETE))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_UNRECOGNIZED",
            "error": "Unrecognized request",
        })))
        .mount(server.server())
        .await;
    let end = sign_out_devices(&session, &[old()], None).await;
    assert!(matches!(end, Err(DevicesError::SignOut(_))), "{end:?}");

    server.oauth().mock_server_metadata().ok().mount().await;
    let end = sign_out_devices(&session, &[old()], None).await;
    assert!(matches!(end, Ok(DeviceSignOut::OnWebsite(_))), "{end:?}");
}
