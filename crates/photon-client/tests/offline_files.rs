//! A file sent with no way to the homeserver is kept, and goes out once there is one, also when
//! Photon was closed in between (backlog B85).

#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]
#![recursion_limit = "256"]

use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::AccountSession;
use photon_client::AuthKind;
use photon_client::CorrelationId;
use photon_client::SendQueueWatch;
use photon_client::SessionMeta;
use photon_client::SessionSecrets;
use photon_client::SignedIn;
use photon_client::SyncStatus;
use photon_client::TimelineHandle;
use photon_platform::fake::FakeSecretStore;
use tokio::sync::watch;
use wiremock::Mock;
use wiremock::MockServer;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

const CONTENTS: &[u8] = b"what the file says";

fn account(homeserver: &str) -> AccountSession {
    AccountSession::new(
        SessionMeta {
            user_id: "@alice:example.org".into(),
            device_id: "FILEDEV".into(),
            homeserver: homeserver.into(),
            auth_kind: AuthKind::Password,
            oauth_client_id: None,
        },
        SessionSecrets {
            access_token: "syt_token".into(),
            refresh_token: None,
            store_passphrase: vec![0xCD; 32],
        },
    )
}

async fn serve(listener: TcpListener) -> MockServer {
    MockServer::builder().listener(listener).start().await
}

/// A homeserver that takes files and messages.
async fn taking(listener: TcpListener) -> MockServer {
    let server = serve(listener).await;
    for (verb, path, answer) in [
        (
            "GET",
            "/versions$",
            serde_json::json!({ "versions": ["v1.11"] }),
        ),
        (
            "GET",
            "/media/config$",
            serde_json::json!({ "m.upload.size": 50_000_000 }),
        ),
        (
            "POST",
            "/media/v3/upload",
            serde_json::json!({ "content_uri": "mxc://example.org/file" }),
        ),
        (
            "PUT",
            "/send/m.room.message/",
            serde_json::json!({ "event_id": "$file:example.org" }),
        ),
    ] {
        Mock::given(method(verb))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&server)
            .await;
    }
    server
}

/// Whether `server` was sent the file and then the message for it.
async fn has_the_file(server: &MockServer) -> bool {
    for _ in 0..1_000 {
        let requests = server.received_requests().await.expect("recorded");
        let uploaded = requests
            .iter()
            .any(|request| request.url.path().ends_with("/upload") && request.body == CONTENTS);
        let told = requests.iter().any(|request| {
            request.url.path().contains("/send/m.room.message/")
                && String::from_utf8_lossy(&request.body).contains("mxc://example.org/file")
        });
        if uploaded && told {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// Signs in at `listener`'s homeserver, syncs a room, then loses the homeserver and sends a file.
async fn sent_offline(
    listener: TcpListener,
    secrets: &FakeSecretStore,
    store: &Path,
) -> (SignedIn, AccountSession) {
    let server = MatrixMockServer::from_server(serve(listener).await);
    server.mock_versions().ok().mount().await;
    let plain = serde_json::json!({ "errcode": "M_NOT_FOUND", "error": "not encrypted" });
    Mock::given(method("GET"))
        .and(path_regex("/state/m.room.encryption"))
        .respond_with(ResponseTemplate::new(404).set_body_json(plain))
        .mount(server.server())
        .await;
    let account = account(&server.uri());
    account.save(secrets).await.expect("saved");
    let signed_in = SignedIn::restore(account.meta.clone(), secrets, &store.to_path_buf())
        .await
        .expect("restored");
    let room = server
        .sync_joined_room(&signed_in.client, room_id!("!room:example.org"))
        .await;
    room.request_encryption_state().await.expect("known");
    drop(server);
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    handle
        .sender()
        .send_file("notes.txt", CONTENTS.to_vec(), None, None)
        .await
        .expect("queued with no homeserver");
    (signed_in, account)
}

fn port(listener: &TcpListener) -> u16 {
    listener.local_addr().expect("bound").port()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_sent_offline_goes_out_when_the_homeserver_is_back() {
    let first = TcpListener::bind("127.0.0.1:0").expect("binds");
    let port = port(&first);
    let secrets = FakeSecretStore::default();
    let store = tempfile::tempdir().expect("tempdir");
    let (signed_in, _) = sent_offline(first, &secrets, store.path()).await;
    let (status, statuses) = watch::channel(SyncStatus::Offline);
    let _watch = SendQueueWatch::start(&signed_in.client, statuses, &CorrelationId::new());
    let server = taking(TcpListener::bind(("127.0.0.1", port)).expect("binds")).await;
    status.send(SyncStatus::Running).expect("watched");
    assert!(has_the_file(&server).await);
}

#[test]
fn a_file_sent_offline_goes_out_at_the_next_launch() {
    let first = TcpListener::bind("127.0.0.1:0").expect("binds");
    let port = port(&first);
    let secrets = FakeSecretStore::default();
    let store = tempfile::tempdir().expect("tempdir");
    // Each launch has a runtime of its own, so nothing of the first one runs on.
    let launch = tokio::runtime::Runtime::new().expect("starts");
    let (signed_in, account) = launch.block_on(sent_offline(first, &secrets, store.path()));
    drop(signed_in);
    drop(launch);

    let launch = tokio::runtime::Runtime::new().expect("starts");
    launch.block_on(async {
        let server = taking(TcpListener::bind(("127.0.0.1", port)).expect("binds")).await;
        let signed_in = SignedIn::restore(account.meta, &secrets, &store.path().to_path_buf())
            .await
            .expect("restored");
        let (_status, statuses) = watch::channel(SyncStatus::Running);
        let _watch = SendQueueWatch::start(&signed_in.client, statuses, &CorrelationId::new());
        assert!(has_the_file(&server).await);
    });
}
