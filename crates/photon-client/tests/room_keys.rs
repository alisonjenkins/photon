//! Exporting the room keys writes a file that another client can import.
#![allow(clippy::expect_used)]

use matrix_sdk::ruma::{OwnedUserId, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_base::crypto::EncryptionSettings;
use photon_client::room_keys::ImportError;
use photon_client::room_keys::Imported;
use photon_client::{CorrelationId, RecoveryKey, room_keys};
use photon_observability_test::LogCapture;

const PASSPHRASE: &str = "correct horse battery";

/// A client that holds the key of one room.
async fn client_with_a_key(server: &MatrixMockServer) -> matrix_sdk::Client {
    let client = server.client_builder().build().await;
    let guard = client.olm_machine_for_testing().await;
    guard
        .as_ref()
        .expect("signed in")
        .share_room_key(
            room_id!("!room:example.org"),
            std::iter::empty::<&OwnedUserId>().map(AsRef::as_ref),
            EncryptionSettings::default(),
        )
        .await
        .expect("a room key");
    drop(guard);
    client
}

#[tokio::test]
async fn another_client_reads_the_export_with_the_passphrase_alone() {
    let capture = LogCapture::new();
    capture.install_global();
    let server = MatrixMockServer::new().await;
    let client = client_with_a_key(&server).await;
    let folder = tempfile::tempdir().expect("temp dir");
    let path = folder.path().join("keys.txt");
    let id = CorrelationId::new();

    let passphrase = RecoveryKey::new(PASSPHRASE.to_owned());
    room_keys::export(&client, &id, path.clone(), &passphrase)
        .await
        .expect("exported");

    let written = std::fs::read_to_string(&path).expect("the file");
    assert!(written.starts_with("-----BEGIN MEGOLM SESSION DATA-----"));
    let other = server.client_builder().build().await;
    let wrong = RecoveryKey::new("wrong".to_owned());
    assert!(matches!(
        room_keys::import(&other, &id, path.clone(), &wrong).await,
        Err(ImportError::WrongPassphrase)
    ));
    let first = room_keys::import(&other, &id, path.clone(), &passphrase).await;
    assert_eq!(first.expect("imported"), Imported { new: 1, total: 1 });
    let again = room_keys::import(&other, &id, path, &passphrase).await;
    assert_eq!(again.expect("imported"), Imported { new: 0, total: 1 });

    let spans = capture.spans();
    assert!(
        spans
            .iter()
            .any(|span| span.name == "room_keys.export"
                && span.field("session_id") == Some(id.as_str()))
    );
    for span in spans {
        assert!(!format!("{:?}", span.fields).contains(PASSPHRASE));
    }
    for event in capture.events() {
        assert!(!format!("{:?}", event.fields).contains(PASSPHRASE));
    }
}

#[tokio::test]
async fn a_folder_that_is_gone_is_an_error() {
    let server = MatrixMockServer::new().await;
    let client = client_with_a_key(&server).await;
    let folder = tempfile::tempdir().expect("temp dir");
    let path = folder.path().join("gone").join("keys.txt");
    let passphrase = RecoveryKey::new(PASSPHRASE.to_owned());
    assert!(
        room_keys::export(&client, &CorrelationId::new(), path, &passphrase)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_file_that_is_no_export_is_told_from_a_wrong_passphrase() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let folder = tempfile::tempdir().expect("temp dir");
    let path = folder.path().join("keys.txt");
    let passphrase = RecoveryKey::new(PASSPHRASE.to_owned());
    let id = CorrelationId::new();
    for content in [
        b"a shopping list".as_slice(),
        &[0xff, 0xd8, 0xff],
        b"-----BEGIN MEGOLM SESSION DATA-----\n!!!\n-----END MEGOLM SESSION DATA-----",
    ] {
        std::fs::write(&path, content).expect("written");
        let read = room_keys::import(&client, &id, path.clone(), &passphrase).await;
        assert!(
            matches!(read, Err(ImportError::NotAnExport(_))),
            "{content:?} gave {read:?}"
        );
    }

    let gone = folder.path().join("gone.txt");
    let read = room_keys::import(&client, &id, gone, &passphrase).await;
    assert!(matches!(read, Err(ImportError::Read(_))), "{read:?}");
}
