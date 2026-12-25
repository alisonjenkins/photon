//! The older browser sign-in (`m.login.sso`), on a homeserver without OIDC: its page redirects
//! back with a login token.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{
    AuthKind, OAuthSignInError, OAuthSignInRequest, OpenBrowserError, SignInRefusal, SignedIn,
    sign_in_with_oauth,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, ResponseTemplate};

/// A homeserver without OIDC that signs in in the ways of `flows`, and takes the token `once`.
async fn homeserver(flows: Value) -> MatrixMockServer {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    server.mock_who_am_i().ok().mount().await;
    server
        .oauth()
        .mock_server_metadata()
        .error_unrecognized()
        .mount()
        .await;
    let login = "/_matrix/client/v3/login";
    Mock::given(method("GET"))
        .and(path(login))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "flows": flows })))
        .mount(server.server())
        .await;
    Mock::given(method("POST"))
        .and(path(login))
        .and(body_partial_json(json!({
            "type": "m.login.token",
            "token": "once",
            "initial_device_display_name": photon_types::product::SESSION_NAME,
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "1234",
            "device_id": "DEVICE",
            "user_id": "@alice:example.org",
        })))
        .mount(server.server())
        .await;
    server
}

fn sso() -> Value {
    json!([{ "type": "m.login.sso" }, { "type": "m.login.token" }])
}

const fn request(homeserver: &str) -> OAuthSignInRequest<'_> {
    OAuthSignInRequest {
        homeserver,
        client_name: "Photon",
        client_uri: "https://photon.example.org",
        timeout: Duration::from_secs(10),
        create_account: false,
    }
}

async fn visit(url: Url) {
    let port = url.port().expect("port");
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connect to the listener");
    let target = format!("{}?{}", url.path(), url.query().unwrap_or_default());
    let head = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await.expect("write");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.expect("read");
}

/// The user's browser. It is sent back to the address in the page's own, first with a token but
/// without this sign-in's secret, then as the homeserver would: with `token` added.
fn browser(
    page: Arc<Mutex<Option<Url>>>,
    token: Option<&'static str>,
) -> impl FnOnce(Url) -> Result<(), OpenBrowserError> {
    move |url| {
        let back = url
            .query_pairs()
            .find_map(|(key, value)| (key == "redirectUrl").then(|| Url::parse(&value)))
            .expect("a way back")
            .expect("an address");
        *page.lock().expect("lock") = Some(url);
        let mut forged = back.clone();
        forged.set_query(Some("loginToken=someone-elses"));
        let mut real = back;
        if let Some(token) = token {
            real.query_pairs_mut().append_pair("loginToken", token);
        }
        tokio::spawn(async move {
            visit(forged).await;
            visit(real).await;
        });
        Ok(())
    }
}

#[tokio::test]
async fn the_page_signs_in_and_the_session_can_be_restored() {
    let server = homeserver(sso()).await;
    let secrets = FakeSecretStore::default();
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    let page = Arc::default();
    let open = browser(Arc::clone(&page), Some("once"));

    let homeserver = server.uri();
    let signed_in = sign_in_with_oauth(&request(&homeserver), open, &secrets, &store)
        .await
        .expect("sign in, and not with the forged token");

    let page = page.lock().expect("lock").take().expect("a page");
    assert!(
        page.as_str().starts_with(&homeserver) && page.path().ends_with("/login/sso/redirect"),
        "{page}"
    );
    let meta = signed_in.session.meta.clone();
    assert_eq!(meta.user_id, "@alice:example.org");
    assert_eq!(meta.auth_kind, AuthKind::Password);
    assert_eq!(meta.oauth_client_id, None);

    drop(signed_in.client);
    let restored = SignedIn::restore(meta, &secrets, &store)
        .await
        .expect("restore");
    assert_eq!(restored.session.secrets.access_token, "1234");
}

#[tokio::test]
async fn a_redirect_without_a_token_or_with_a_refused_one_leaves_nothing_behind() {
    let server = homeserver(sso()).await;
    let homeserver = server.uri();
    for token in [None, Some("expired")] {
        let secrets = FakeSecretStore::default();
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("store");
        let open = browser(Arc::default(), token);
        let error = sign_in_with_oauth(&request(&homeserver), open, &secrets, &store)
            .await
            .expect_err("no session");
        match token {
            None => assert!(
                matches!(error, OAuthSignInError::NoLoginToken { .. }),
                "{error:?}"
            ),
            Some(_) => assert!(
                matches!(error, OAuthSignInError::Finish { .. }),
                "{error:?}"
            ),
        }
        assert!(!store.exists());
    }
}

#[tokio::test]
async fn a_homeserver_without_a_page_or_for_a_new_account_says_so() {
    for (flows, create_account) in [
        (json!([{ "type": "m.login.password" }]), false),
        (sso(), true),
    ] {
        let server = homeserver(flows).await;
        let homeserver = server.uri();
        let request = OAuthSignInRequest {
            create_account,
            ..request(&homeserver)
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("store");
        let open = |_| Err("nothing is to be opened".into());
        let error = sign_in_with_oauth(&request, open, &FakeSecretStore::default(), &store)
            .await
            .expect_err("no page");
        assert_eq!(error.refusal(), Some(SignInRefusal::SsoNotOffered));
    }
}
