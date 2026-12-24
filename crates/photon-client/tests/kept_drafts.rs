//! Drafts kept in the account's store between launches.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::AccountSession;
use photon_client::AuthKind;
use photon_client::SessionMeta;
use photon_client::SessionSecrets;
use photon_client::SignedIn;
use photon_client::keep_drafts;
use photon_client::kept_drafts;
use photon_platform::fake::FakeSecretStore;

const WRITTEN: &str = "meet me by the old oak";

/// One launch of the app, on the store at `dir`.
async fn launch(server: &MatrixMockServer, dir: &Path) -> SignedIn {
    let session = AccountSession::new(
        SessionMeta {
            user_id: "@alice:example.org".into(),
            device_id: "KEPTDEV".into(),
            homeserver: server.uri(),
            auth_kind: AuthKind::Password,
            oauth_client_id: None,
        },
        SessionSecrets {
            access_token: "syt_kept".into(),
            refresh_token: None,
            store_passphrase: vec![0xAB; 32],
        },
    );
    let secrets = FakeSecretStore::default();
    session.save(&secrets).await.expect("save");
    SignedIn::restore(session.meta.clone(), &secrets, &dir.to_path_buf())
        .await
        .expect("restore")
}

/// Whether any file under `dir` holds `words` as they are.
fn holds(dir: &Path, words: &str) -> bool {
    std::fs::read_dir(dir)
        .expect("the folder is read")
        .map(|entry| entry.expect("an entry").path())
        .any(|path| {
            if path.is_dir() {
                return holds(&path, words);
            }
            let bytes = std::fs::read(&path).expect("the file is read");
            bytes
                .windows(words.len())
                .any(|window| window == words.as_bytes())
        })
}

#[tokio::test]
async fn drafts_come_back_after_a_restart_and_are_encrypted_on_disk() {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    let dir = tempfile::tempdir().expect("tempdir");

    let first = launch(&server, dir.path()).await;
    assert_eq!(kept_drafts(&first).await.expect("read"), None);
    keep_drafts(&first, Some(WRITTEN.to_owned()))
        .await
        .expect("kept");
    assert!(!holds(dir.path(), WRITTEN), "a draft is readable on disk");
    drop(first);

    let second = launch(&server, dir.path()).await;
    assert_eq!(
        kept_drafts(&second).await.expect("read").as_deref(),
        Some(WRITTEN)
    );
    keep_drafts(&second, None).await.expect("dropped");
    assert_eq!(kept_drafts(&second).await.expect("read"), None);
}
