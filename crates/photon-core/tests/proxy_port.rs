//! The port as the app builds it obeys the kept proxy choice in sign-in and restore, reading it
//! afresh each time. The mock homeserver doubles as the HTTP proxy: `.invalid` names never
//! resolve (RFC 6761), so an answer proves the proxy was asked.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used)]

#[path = "../../photon-client/tests/tls/mod.rs"]
mod tls;

use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use futures_channel::mpsc::unbounded;
use photon_api::session::Password;
use photon_api::session::PasswordSignIn;
use photon_api::session::SsoSignIn;
use photon_core::authorities::AuthoritySettings;
use photon_core::client_port::AccountInfo;
use photon_core::client_port::ClientPortError;
use photon_core::client_port::RealPort;
use photon_core::client_port::RealPortConfig;
use photon_core::client_port::SessionPort;
use photon_core::own_certificate::OwnCertificateSettings;
use photon_core::own_certificate::keep_key;
use photon_core::proxy::ProxyMode;
use photon_core::proxy::ProxyPrefs;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsStorage;
use photon_platform::SecretStore;
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path;

const ELSEWHERE: &str = "http://something.invalid";

async fn homeserver() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/_matrix/client/versions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "versions": ["v1.12"] })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/login"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "token",
            "device_id": "DEVICE",
            "user_id": "@alice:example.org",
        })))
        .mount(&server)
        .await;
    server
}

fn settings() -> ProxySettings {
    ProxySettings::kept_in(Arc::new(MemoryStorage::default()), Some("/settings".into()))
}

fn port(dir: &Path, secrets: &Arc<FakeSecretStore>, proxy: &ProxySettings) -> RealPort {
    let secrets: Arc<dyn SecretStore> = Arc::<FakeSecretStore>::clone(secrets);
    RealPort::new(RealPortConfig {
        secrets,
        store: dir.join("store"),
        proxy: proxy.clone(),
        device_name: "Photon".to_owned(),
        session_file: Some(SessionMetaFile::new(dir.join("session.json"))),
    })
    .expect("the port")
}

fn choose(settings: &ProxySettings, address: &str) {
    settings
        .write(&ProxyPrefs {
            mode: ProxyMode::Proxy,
            address: address.to_owned(),
            has_password: false,
        })
        .expect("kept");
}

fn alice(homeserver: &str) -> PasswordSignIn {
    PasswordSignIn {
        homeserver: homeserver.to_owned(),
        username: "alice".to_owned(),
        password: Password::new("pw".to_owned()),
    }
}

/// An address nothing listens on.
fn dead_proxy() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    format!("http://{}", listener.local_addr().expect("address"))
}

/// Ask for a QR code that a phone signs this device in with.
async fn with_phone(port: &RealPort, homeserver: String) -> Result<AccountInfo, ClientPortError> {
    let (steps, _shown) = unbounded();
    let (_typed, digits) = unbounded();
    port.sign_in_with_phone(homeserver, steps, digits).await
}

async fn heard(server: &MockServer) -> usize {
    server.received_requests().await.expect("requests").len()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_choice_made_after_the_port_was_built_holds_for_sign_in_and_restore() {
    let proxy = homeserver().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let secrets = Arc::new(FakeSecretStore::default());
    let settings = settings();
    let first = port(dir.path(), &secrets, &settings);
    choose(&settings, &proxy.uri());
    first
        .sign_in_password(alice(ELSEWHERE))
        .await
        .expect("sign in through the proxy");
    for request in proxy.received_requests().await.expect("requests") {
        assert_eq!(request.url.host_str(), Some("something.invalid"));
    }
    drop(first);

    settings
        .write(&ProxyPrefs {
            mode: ProxyMode::Proxy,
            ..ProxyPrefs::default()
        })
        .expect("kept");
    let restored = port(dir.path(), &secrets, &settings)
        .restore_session()
        .await;
    assert!(
        matches!(restored, Err(ClientPortError::Proxy { .. })),
        "{restored:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unusable_choice_sends_nothing() {
    let server = homeserver().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = settings();
    choose(&settings, "");
    let port = port(dir.path(), &Arc::default(), &settings);

    let password = port.sign_in_password(alice(&server.uri())).await;
    assert!(
        matches!(password, Err(ClientPortError::Proxy { .. })),
        "{password:?}"
    );
    let sso = port
        .sign_in_sso(SsoSignIn {
            homeserver: server.uri(),
            create_account: false,
        })
        .await;
    assert!(matches!(sso, Err(ClientPortError::Proxy { .. })), "{sso:?}");
    let phone = with_phone(&port, server.uri()).await;
    assert!(
        matches!(phone, Err(ClientPortError::Proxy { .. })),
        "{phone:?}"
    );
    let found = port.find_server(server.uri()).await;
    assert!(
        matches!(found, Err(ClientPortError::Proxy { .. })),
        "{found:?}"
    );
    assert_eq!(heard(&server).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_proxy_is_named_and_the_homeserver_hears_nothing() {
    let server = homeserver().await;
    let dir = tempfile::tempdir().expect("tempdir");
    let settings = settings();
    let address = dead_proxy();
    choose(&settings, &address);
    let port = port(dir.path(), &Arc::default(), &settings);

    let error = port
        .sign_in_password(alice(&server.uri()))
        .await
        .expect_err("nothing answers at the proxy");
    assert!(error.to_string().contains(&address), "{error}");
    let sso = port
        .sign_in_sso(SsoSignIn {
            homeserver: server.uri(),
            create_account: false,
        })
        .await
        .expect_err("nothing answers at the proxy");
    assert!(sso.to_string().contains(&address), "{sso}");
    let phone = with_phone(&port, server.uri())
        .await
        .expect_err("nothing answers at the proxy");
    assert!(phone.to_string().contains(&address), "{phone}");
    let found = port
        .find_server(server.uri())
        .await
        .expect_err("nothing answers at the proxy");
    assert!(found.to_string().contains(&address), "{found}");
    assert_eq!(heard(&server).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_homeserver_of_the_users_own_authority_is_reached_once_that_is_trusted() {
    let server = homeserver().await;
    let authority = tls::TestAuthority::new();
    let port_number = tls::in_front_of(*server.address(), authority.server(2090)).await;
    let address = format!("https://localhost:{port_number}");
    let storage = Arc::new(MemoryStorage::default());
    let files: Arc<dyn SettingsStorage> = Arc::<MemoryStorage>::clone(&storage);
    let settings = ProxySettings::kept_in(files, Some("/settings".into()));
    let dir = tempfile::tempdir().expect("tempdir");
    let port = port(dir.path(), &Arc::default(), &settings);

    let said = "an authority this computer does not know";
    let found = port.find_server(address.clone()).await;
    let error = found.expect_err("not trusted yet");
    assert!(error.to_string().contains(said), "{error}");
    let error = port
        .sign_in_password(alice(&address))
        .await
        .expect_err("not trusted yet");
    assert!(error.to_string().contains(said), "{error}");
    let error = with_phone(&port, address.clone())
        .await
        .expect_err("not trusted yet");
    assert!(error.to_string().contains(said), "{error}");
    assert_eq!(heard(&server).await, 0);

    storage
        .write(Path::new("/ca.crt"), &authority.der())
        .expect("written");
    AuthoritySettings::beside(settings)
        .trust_file("/ca.crt")
        .expect("trusted");
    // This one keeps no QR codes, which it can only say once it is reached.
    let _ = with_phone(&port, address.clone()).await;
    assert!(heard(&server).await > 0, "the QR code went another way");
    port.sign_in_password(alice(&address))
        .await
        .expect("sign in");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_homeserver_for_members_lets_in_who_shows_a_certificate() {
    let server = homeserver().await;
    let authority = tls::TestAuthority::new();
    let certificate = authority.server(2090);
    let port_number =
        tls::in_front_of_members(*server.address(), certificate, &authority).await;
    let address = format!("https://localhost:{port_number}");
    let storage = Arc::new(MemoryStorage::default());
    let files: Arc<dyn SettingsStorage> = Arc::<MemoryStorage>::clone(&storage);
    let settings = ProxySettings::kept_in(files, Some("/settings".into()));
    let dir = tempfile::tempdir().expect("tempdir");
    let secrets = Arc::new(FakeSecretStore::default());
    let port = port(dir.path(), &secrets, &settings);
    storage
        .write(Path::new("/ca.crt"), &authority.der())
        .expect("written");
    AuthoritySettings::beside(settings.clone())
        .trust_file("/ca.crt")
        .expect("trusted");

    let error = port
        .find_server(address.clone())
        .await
        .expect_err("turned away");
    let said = "only those who show a certificate";
    assert!(error.to_string().contains(said), "{error}");

    let mine = authority.server(2090).pem();
    storage
        .write(Path::new("/me.pem"), mine.as_bytes())
        .expect("written");
    let kept = OwnCertificateSettings::beside(settings);
    let own = kept.from_file("/me.pem").expect("a certificate and key");
    kept.write(Some(&own)).expect("kept");
    // Half kept is an error, not a connection without it.
    let half = port.find_server(address.clone()).await;
    assert!(matches!(half, Err(ClientPortError::Proxy { .. })), "{half:?}");
    keep_key(&*secrets, Some(&own)).await.expect("kept");
    port.sign_in_password(alice(&address))
        .await
        .expect("sign in");
}
