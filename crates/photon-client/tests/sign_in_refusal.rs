//! A homeserver that does not sign the user in is asked why, against a mock homeserver.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{
    OAuthSignInRequest, PasswordCredentials, SignInRefusal, sign_in_with_oauth,
    sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, ResponseTemplate};

const LOGIN: &str = "/_matrix/client/v3/login";

/// Why a password sign-in at `homeserver` was refused.
async fn password_refusal(homeserver: &str) -> Option<SignInRefusal> {
    let dir = tempfile::tempdir().expect("tempdir");
    let credentials = PasswordCredentials {
        homeserver,
        username: "alice",
        password: "not-a-real-secret",
    };
    let secrets = FakeSecretStore::default();
    let store = dir.path().join("store");
    let refused = sign_in_with_password(&credentials, "Photon", &secrets, &store).await;
    assert!(!store.exists(), "a refused sign-in leaves nothing behind");
    refused.expect_err("refused").refusal()
}

/// A homeserver that answers every login with `status` and `body`, and lists `flow` as its way
/// to sign in.
async fn answering(status: u16, body: Value, flow: &str) -> MatrixMockServer {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    Mock::given(method("POST"))
        .and(path(LOGIN))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path(LOGIN))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "flows": [{ "type": flow }] })),
        )
        .mount(server.server())
        .await;
    server
}

async fn refused_with(status: u16, errcode: &str, flow: &str) -> Option<SignInRefusal> {
    let body = json!({ "errcode": errcode, "error": "No." });
    let server = answering(status, body, flow).await;
    password_refusal(&server.uri()).await
}

#[tokio::test]
async fn a_closed_or_locked_account_is_named() {
    let password = "m.login.password";
    assert_eq!(
        refused_with(403, "M_USER_DEACTIVATED", password).await,
        Some(SignInRefusal::AccountClosed)
    );
    assert_eq!(
        refused_with(401, "M_USER_LOCKED", password).await,
        Some(SignInRefusal::AccountLocked)
    );
}

#[tokio::test]
async fn a_wrong_password_has_a_name_of_its_own_already() {
    assert_eq!(
        refused_with(403, "M_FORBIDDEN", "m.login.password").await,
        None
    );
}

#[tokio::test]
async fn a_homeserver_without_passwords_says_so() {
    for (status, errcode) in [(400, "M_UNKNOWN"), (404, "M_UNRECOGNIZED")] {
        assert_eq!(
            refused_with(status, errcode, "m.login.sso").await,
            Some(SignInRefusal::PasswordNotOffered),
            "{errcode}"
        );
    }
    assert_eq!(
        refused_with(400, "M_UNKNOWN", "m.login.password").await,
        None,
        "it takes passwords, so the reason is another one"
    );
}

#[tokio::test]
async fn too_many_attempts_say_how_long_to_wait() {
    let body = json!({
        "errcode": "M_LIMIT_EXCEEDED",
        "error": "Too many requests",
        "retry_after_ms": 1000,
    });
    let server = answering(429, body, "m.login.password").await;
    assert_eq!(
        password_refusal(&server.uri()).await,
        Some(SignInRefusal::TooManyAttempts {
            wait: Some(Duration::from_secs(1))
        })
    );
}

#[tokio::test]
async fn a_homeserver_that_is_down_behind_its_proxy_is_in_trouble() {
    let server = answering(502, json!("Bad gateway"), "m.login.password").await;
    assert_eq!(
        password_refusal(&server.uri()).await,
        Some(SignInRefusal::ServerTrouble)
    );
}

#[tokio::test]
async fn nothing_at_the_address_is_no_connection() {
    // A port that was free a moment ago: nothing listens there.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    drop(listener);
    assert_eq!(
        password_refusal(&format!("http://{address}")).await,
        Some(SignInRefusal::NoConnection)
    );
}

#[tokio::test]
async fn a_homeserver_without_oauth_has_no_single_sign_on() {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    // What a homeserver says to every address it does not know.
    Mock::given(method("GET"))
        .and(path_regex("auth_metadata$"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "errcode": "M_UNRECOGNIZED", "error": "No." })),
        )
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = server.uri();
    let request = OAuthSignInRequest {
        homeserver: &uri,
        client_name: "Photon",
        client_uri: "https://photon.example.org",
        timeout: Duration::from_secs(5),
        create_account: false,
    };
    let refused = sign_in_with_oauth(
        &request,
        |_| Ok(()),
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect_err("no single sign-on");
    assert_eq!(refused.refusal(), Some(SignInRefusal::SsoNotOffered));
}
