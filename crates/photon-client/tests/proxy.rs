//! Every homeserver request follows the chosen proxy, and none is sent around it.
//!
//! The mock homeserver doubles as the HTTP proxy: it answers a request for another host's
//! address. `.invalid` names never resolve (RFC 6761), so an answer proves the proxy was asked.

#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;
mod socks;

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use matrix_sdk::config::SyncSettings;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::AccountSession;
use photon_client::Connection;
use photon_client::OAuthSignInRequest;
use photon_client::PasswordCredentials;
use photon_client::ProxyAddress;
use photon_client::ProxyChoice;
use photon_client::SignedIn;
use photon_client::find_server_through;
use photon_client::sign_in_with_oauth_through;
use photon_client::sign_in_with_password_through;
use photon_observability_test::LogCapture;
use photon_platform::fake::FakeSecretStore;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

use socks::Socks;

const ELSEWHERE: &str = "http://something.invalid";
/// Every ASCII mark a password may hold that means something in an address.
const PROXY_PASSWORD: &str = "LEAK:/?#[]@!$&'()*+,;=%25 \"<>\\^`{|}~";

fn through(address: &str) -> Connection {
    ProxyChoice::Through(ProxyAddress::parse(address).expect("proxy address")).into()
}

/// `address` with a login whose password needs every kind of escaping.
fn with_login(scheme: &str, address: SocketAddr) -> Connection {
    let mut url = url::Url::parse(&format!("{scheme}://{address}")).expect("url");
    url.set_username("me").expect("username");
    url.set_password(Some(&PROXY_PASSWORD.replace('%', "%25")))
        .expect("password");
    through(url.as_str())
}

async fn sign_in(
    proxy: &Connection,
    homeserver: &str,
    secrets: &FakeSecretStore,
    store: &Path,
) -> Result<SignedIn, photon_client::PasswordSignInError> {
    sign_in_with_password_through(
        proxy,
        &PasswordCredentials {
            homeserver,
            username: "alice",
            password: "pw",
        },
        "Photon",
        secrets,
        &store.to_path_buf(),
    )
    .await
}

/// An address nothing listens on.
async fn dead_address() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    listener.local_addr().expect("address")
}

fn whole(error: &dyn std::error::Error) -> String {
    let mut text = format!("{error} {error:?}");
    let mut source = error.source();
    while let Some(error) = source {
        text = format!("{text} {error}");
        source = error.source();
    }
    text
}

#[tokio::test]
async fn sign_in_and_restore_go_through_an_http_proxy() {
    let proxy = homeserver::password_homeserver("token", "DEVICE").await;
    let choice = through(&proxy.uri());
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    let secrets = FakeSecretStore::default();

    let signed_in = sign_in(&choice, ELSEWHERE, &secrets, &store)
        .await
        .expect("sign in through the proxy");
    let meta = signed_in.session.meta.clone();
    drop(signed_in);

    proxy.mock_sync().ok(|_| {}).mount().await;
    let restored = SignedIn::restore_through(&choice, meta, &secrets, &store)
        .await
        .expect("restore");
    restored
        .client
        .sync_once(SyncSettings::default())
        .await
        .expect("sync through the proxy");

    let requests = proxy.server().received_requests().await.expect("requests");
    assert!(!requests.is_empty());
    for request in requests {
        assert_eq!(request.url.host_str(), Some("something.invalid"));
    }
}

#[tokio::test]
async fn the_homeserver_is_looked_for_through_the_proxy() {
    let proxy = homeserver::password_homeserver("token", "DEVICE").await;
    let found = find_server_through(&through(&proxy.uri()), ELSEWHERE)
        .await
        .expect("found through the proxy");
    assert_eq!(found.homeserver.trim_end_matches('/'), ELSEWHERE);
    let requests = proxy.server().received_requests().await.expect("requests");
    assert!(!requests.is_empty());
    for request in requests {
        assert_eq!(request.url.host_str(), Some("something.invalid"));
    }
}

#[tokio::test]
async fn single_sign_on_goes_through_the_proxy() {
    let proxy = MatrixMockServer::new().await;
    proxy.mock_versions().ok().mount().await;
    proxy.oauth().mock_server_metadata().ok().mount().await;
    proxy.oauth().mock_registration().ok().mount().await;
    let dir = tempfile::tempdir().expect("tempdir");

    // Nobody answers the page, so the sign-in ends at its timeout.
    let ended = sign_in_with_oauth_through(
        &through(&proxy.uri()),
        &OAuthSignInRequest {
            homeserver: ELSEWHERE,
            client_name: "Photon",
            client_uri: "https://photon.example",
            timeout: Duration::from_millis(10),
            create_account: false,
        },
        |_| Ok(()),
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await;

    assert!(ended.is_err());
    let requests = proxy.server().received_requests().await.expect("requests");
    assert!(
        requests
            .iter()
            .any(|request| request.url.host_str() == Some("something.invalid")),
        "nothing went through the proxy"
    );
}

#[tokio::test]
async fn a_dead_proxy_fails_and_the_homeserver_hears_nothing() {
    let homeserver = homeserver::password_homeserver("token", "DEVICE").await;
    let dead = dead_address().await;
    let dir = tempfile::tempdir().expect("tempdir");

    for scheme in ["http", "https", "socks5", "socks5h"] {
        let store = dir.path().join(scheme);
        let refused = sign_in(
            &through(&format!("{scheme}://{dead}")),
            &homeserver.uri(),
            &FakeSecretStore::default(),
            &store,
        )
        .await;

        assert!(refused.is_err(), "{scheme} signed in without its proxy");
        assert!(!store.exists(), "{scheme} left a store behind");
    }
    let heard = homeserver.server().received_requests().await;
    assert_eq!(heard.expect("requests").len(), 0);
}

#[tokio::test]
async fn a_secure_homeserver_is_reached_by_a_tunnel_through_the_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let first_line = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut head = [0_u8; 512];
        let read = stream.read(&mut head).await.expect("read");
        let head = String::from_utf8_lossy(head.get(..read).expect("head")).into_owned();
        head.lines().next().unwrap_or_default().to_owned()
    });
    let dir = tempfile::tempdir().expect("tempdir");

    let refused = sign_in(
        &through(&format!("http://{address}")),
        "https://something.invalid",
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await;

    assert!(refused.is_err());
    assert_eq!(
        first_line.await.expect("proxy"),
        "CONNECT something.invalid:443 HTTP/1.1"
    );
}

#[tokio::test]
async fn socks5h_leaves_the_name_lookup_to_the_proxy() {
    let homeserver = homeserver::password_homeserver("token", "DEVICE").await;
    let proxy = Socks::start(*homeserver.server().address()).await;
    let dir = tempfile::tempdir().expect("tempdir");

    sign_in(
        &through(&format!("socks5h://{}", proxy.address)),
        ELSEWHERE,
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect("sign in through the proxy");

    let asked = proxy.asked();
    assert!(!asked.is_empty());
    for asked in asked {
        assert!(asked.is_name, "looked up on this device: {asked:?}");
        assert_eq!(asked.host, "something.invalid");
    }
}

#[tokio::test]
async fn no_proxy_connects_directly() {
    let homeserver = homeserver::password_homeserver("token", "DEVICE").await;
    let dir = tempfile::tempdir().expect("tempdir");

    sign_in(
        &ProxyChoice::Direct.into(),
        &homeserver.uri(),
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect("sign in directly");
}

#[tokio::test]
async fn the_proxy_gets_its_login_and_no_log_or_error_does() {
    let capture = LogCapture::new();
    capture.install_global();
    let http = homeserver::password_homeserver("token", "DEVICE").await;
    let socks = Socks::start(*http.server().address()).await;
    let dir = tempfile::tempdir().expect("tempdir");
    let secrets = FakeSecretStore::default();

    let http_choice = with_login("http", *http.server().address());
    sign_in(&http_choice, ELSEWHERE, &secrets, &dir.path().join("http"))
        .await
        .expect("http proxy");
    let requests = http.server().received_requests().await.expect("requests");
    let sent = requests
        .iter()
        .find_map(|request| request.headers.get("proxy-authorization"))
        .expect("a proxy login")
        .to_str()
        .expect("text")
        .to_owned();
    assert_eq!(sent, basic(&format!("me:{PROXY_PASSWORD}")));

    let socks_choice = with_login("socks5h", socks.address);
    sign_in(
        &socks_choice,
        ELSEWHERE,
        &secrets,
        &dir.path().join("socks"),
    )
    .await
    .expect("socks proxy");
    assert_eq!(
        socks.asked().first().and_then(|asked| asked.login.clone()),
        Some(("me".to_owned(), PROXY_PASSWORD.to_owned()))
    );

    let dead = with_login("socks5h", dead_address().await);
    let Err(error) = sign_in(&dead, ELSEWHERE, &secrets, &dir.path().join("dead")).await else {
        panic!("signed in through a dead proxy");
    };

    let mut said = vec![whole(&error)];
    said.extend(capture.events().iter().map(|event| format!("{event:?}")));
    said.extend(capture.spans().iter().map(|span| format!("{span:?}")));
    let encoded = sent.trim_start_matches("Basic ");
    for text in said {
        assert!(!text.contains("LEAK"), "{text}");
        assert!(!text.contains(encoded), "{text}");
    }
}

#[tokio::test]
async fn a_restored_client_does_not_fall_back_to_a_direct_connection() {
    let homeserver = homeserver::password_homeserver("token", "DEVICE").await;
    homeserver.mock_sync().ok(|_| {}).expect(0).mount().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    let secrets = FakeSecretStore::default();
    let signed_in = sign_in(&ProxyChoice::Direct.into(), &homeserver.uri(), &secrets, &store)
        .await
        .expect("sign in");
    let meta = signed_in.session.meta.clone();
    drop(signed_in);

    let session = AccountSession::restore(meta, &secrets)
        .await
        .expect("session");
    let dead = through(&format!("socks5h://{}", dead_address().await));
    let client = session
        .restore_client_through(&dead, &store)
        .await
        .expect("restore makes no request");

    let sync = client.sync_once(SyncSettings::default()).await;
    assert!(sync.is_err());
}

/// The header an HTTP proxy expects for `login`.
fn basic(login: &str) -> String {
    use matrix_sdk::ruma::serde::Base64;
    use matrix_sdk::ruma::serde::base64::Standard;

    let encoded: Base64<Standard, _> = Base64::new(login.as_bytes().to_vec());
    let mut text = encoded.encode();
    while text.len() % 4 != 0 {
        text.push('=');
    }
    format!("Basic {text}")
}
