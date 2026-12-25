//! Several accounts over the live port and a mock homeserver (backlog row B125): each keeps its
//! own store and secrets, on switching and over a restart, and signing one out leaves the other.
#![cfg(all(feature = "fake", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used)]

use std::sync::Arc;

use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::session::Password;
use photon_api::session::PasswordSignIn;
use photon_core::client_port::AccountInfo;
use photon_core::client_port::ClientPortError;
use photon_core::client_port::RealPort;
use photon_core::client_port::RealPortConfig;
use photon_core::client_port::SessionPort;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_platform::SecretStore;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::Request;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path;

const ALICE: &str = "@alice:example.org";
const WORK: &str = "@work:example.org";

/// Signs in whoever asks, each time as a new device.
async fn homeserver() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/_matrix/client/versions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "versions": ["v1.12"] })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/_matrix/client/v3/login"))
        .respond_with(|request: &Request| {
            let body: Value = serde_json::from_slice(&request.body).expect("a login");
            let device = new_device();
            let user = body.pointer("/identifier/user").and_then(Value::as_str);
            let user = user.expect("who signs in");
            ResponseTemplate::new(200).set_body_json(json!({
                "access_token": format!("token-{user}-{device}"),
                "device_id": device,
                "user_id": user,
            }))
        })
        .mount(&server)
        .await;
    server
}

/// Differs for each sign-in.
fn new_device() -> String {
    use std::sync::atomic::AtomicU32;
    use std::sync::atomic::Ordering;
    static NEXT: AtomicU32 = AtomicU32::new(1);
    format!("DEVICE{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

struct Computer {
    dir: tempfile::TempDir,
    secrets: Arc<FakeSecretStore>,
}

impl Computer {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
            secrets: Arc::default(),
        }
    }

    fn start(&self) -> RealPort {
        let secrets: Arc<dyn SecretStore> = Arc::<FakeSecretStore>::clone(&self.secrets);
        RealPort::new(RealPortConfig {
            secrets,
            store: self.dir.path().join("store"),
            proxy: ProxySettings::system(),
            device_name: "Photon".to_owned(),
            session_file: Some(SessionMetaFile::new(self.dir.path().join("session.json"))),
        })
        .expect("the port")
    }
}

async fn sign_in(port: &RealPort, server: &MockServer, user: &str) -> AccountInfo {
    port.sign_in_password(PasswordSignIn {
        homeserver: server.uri(),
        username: user.to_owned(),
        password: Password::new("pw".to_owned()),
    })
    .await
    .expect("signed in")
}

/// Alice is signed in and set aside, and the work account is in use.
async fn two_accounts(computer: &Computer, server: &MockServer) -> (RealPort, AccountInfo) {
    let port = computer.start();
    let alice = sign_in(&port, server, ALICE).await;
    port.set_account_aside().await.expect("set aside");
    assert!(port.choose_account(AccountChoice::New));
    sign_in(&port, server, WORK).await;
    (port, alice)
}

fn id_of(port: &RealPort, user: &str) -> AccountId {
    let saved = port.saved_accounts().into_iter();
    let mut ids = saved.filter(|saved| saved.user_id == user);
    ids.next().expect("signed in on this computer").id
}

async fn switch_to(port: &RealPort, user: &str) -> AccountInfo {
    port.set_account_aside().await.expect("set aside");
    assert!(port.choose_account(AccountChoice::Saved(id_of(port, user))));
    port.restore_session().await.expect("restored")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_and_back_uses_the_client_that_was_set_aside() {
    let (computer, server) = (Computer::new(), homeserver().await);
    let (port, alice) = two_accounts(&computer, &server).await;

    let back = switch_to(&port, ALICE).await;

    assert_eq!(back.user_id, ALICE);
    assert_eq!(
        back.session_id, alice.session_id,
        "a second client on one store would harm its keys"
    );
    assert_eq!(switch_to(&port, WORK).await.user_id, WORK);
}

#[tokio::test(flavor = "multi_thread")]
async fn both_accounts_are_there_after_a_restart_and_the_last_one_starts() {
    let (computer, server) = (Computer::new(), homeserver().await);
    drop(two_accounts(&computer, &server).await);

    let port = computer.start();

    let started = port.restore_session().await.expect("restored");
    assert_eq!(started.user_id, WORK);
    // Opens Alice's encrypted store, which only its own passphrase does.
    assert_eq!(switch_to(&port, ALICE).await.user_id, ALICE);
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_one_account_out_leaves_the_other_as_it_was() {
    let (computer, server) = (Computer::new(), homeserver().await);
    let (port, _) = two_accounts(&computer, &server).await;

    port.sign_out().await.expect("signed out");

    assert!(computer.dir.path().join("store").is_dir());
    assert!(!computer.dir.path().join("accounts/2/store").is_dir());
    assert_eq!(port.saved_accounts().len(), 1);
    assert!(port.choose_account(AccountChoice::Saved(id_of(&port, ALICE))));
    assert_eq!(
        port.restore_session().await.expect("restored").user_id,
        ALICE
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn one_account_signed_in_twice_is_two_devices_that_share_nothing() {
    let (computer, server) = (Computer::new(), homeserver().await);
    let port = computer.start();
    sign_in(&port, &server, ALICE).await;
    port.set_account_aside().await.expect("set aside");
    assert!(port.choose_account(AccountChoice::New));
    sign_in(&port, &server, ALICE).await;
    port.sign_out().await.expect("signed out");
    drop(port);

    let restored = computer.start().restore_session().await;

    assert_eq!(
        restored.expect("the first sign-in still opens").user_id,
        ALICE
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn another_account_is_not_chosen_while_one_is_live() {
    let (computer, server) = (Computer::new(), homeserver().await);
    let (port, _) = two_accounts(&computer, &server).await;

    assert!(!port.choose_account(AccountChoice::Saved(id_of(&port, ALICE))));
    assert!(!port.choose_account(AccountChoice::New));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_account_that_does_not_sign_in_has_nothing_to_restore() {
    let (computer, server) = (Computer::new(), homeserver().await);
    let port = computer.start();
    sign_in(&port, &server, ALICE).await;
    port.set_account_aside().await.expect("set aside");
    assert!(port.choose_account(AccountChoice::New));

    let restored = port.restore_session().await;

    assert!(matches!(restored, Err(ClientPortError::NoSavedSession)));
    assert!(port.choose_account(AccountChoice::Saved(id_of(&port, ALICE))));
    assert_eq!(port.restore_session().await.expect("back").user_id, ALICE);
}

/// How many requests to sync the homeserver got from `user`.
async fn syncs_of(server: &MockServer, user: &str) -> usize {
    let requests = server.received_requests().await.expect("recorded");
    let bearer = format!("Bearer token-{user}-");
    let theirs = requests.iter().filter(|request| {
        request.url.path().ends_with("/sync")
            && request
                .headers
                .get("authorization")
                .is_some_and(|sent| sent.as_bytes().starts_with(bearer.as_bytes()))
    });
    theirs.count()
}

/// Wait until `user` has asked the homeserver to sync more than `before` times.
async fn syncs_again(server: &MockServer, user: &str, before: usize) -> bool {
    for _ in 0..100_u8 {
        if syncs_of(server, user).await > before {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_not_in_use_syncs_while_it_is_followed() {
    let (computer, server) = (Computer::new(), homeserver().await);
    drop(two_accounts(&computer, &server).await);
    let port = computer.start();
    port.restore_session().await.expect("restored");
    let before = syncs_of(&server, ALICE).await;

    port.follow_other_accounts().await;

    assert!(syncs_again(&server, ALICE, before).await, "it does not sync");
    port.leave_other_accounts().await;
    assert_eq!(switch_to(&port, ALICE).await.user_id, ALICE);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_while_the_others_are_opened_still_opens_each_store_once() {
    let (computer, server) = (Computer::new(), homeserver().await);
    drop(two_accounts(&computer, &server).await);
    let port = computer.start();
    port.restore_session().await.expect("restored");

    let (_, alice) = tokio::join!(port.follow_other_accounts(), switch_to(&port, ALICE));
    port.follow_other_accounts().await;

    assert_eq!(switch_to(&port, WORK).await.user_id, WORK);
    let again = switch_to(&port, ALICE).await;
    assert_eq!(again.session_id, alice.session_id, "a second client was opened");
}
