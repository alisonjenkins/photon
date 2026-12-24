//! Finding the homeserver's own account page, against the mock homeserver.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::PasswordCredentials;
use photon_client::ServerPageFor;
use photon_client::SignedIn;
use photon_client::server_page;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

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
    (server, session)
}

#[tokio::test]
async fn each_thing_to_do_opens_the_page_at_its_own_place() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    server.oauth().mock_server_metadata().ok().mount().await;
    for (what, action) in [
        (ServerPageFor::Details, "org.matrix.profile"),
        (ServerPageFor::CloseAccount, "org.matrix.account_deactivate"),
    ] {
        let page = server_page(&session, what).await.expect("asked");
        let wanted = format!("{}/account?action={action}", server.uri());
        assert_eq!(page.as_deref(), Some(&*wanted));
    }
}

#[tokio::test]
async fn a_server_without_an_account_service_has_no_page() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    Mock::given(method("GET"))
        .and(path_regex("auth_metadata$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_UNRECOGNIZED",
            "error": "Unrecognized request",
        })))
        .mount(server.server())
        .await;
    let page = server_page(&session, ServerPageFor::Details).await;
    assert_eq!(page.expect("asked"), None);
}

#[tokio::test]
async fn a_server_that_breaks_is_an_error_and_not_a_missing_page() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir).await;
    Mock::given(method("GET"))
        .and(path_regex("auth_metadata$"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "errcode": "M_FORBIDDEN",
            "error": "No",
        })))
        .mount(server.server())
        .await;
    let page = server_page(&session, ServerPageFor::CloseAccount).await;
    assert!(page.is_err(), "{page:?}");
}
