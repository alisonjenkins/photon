//! Changing the recovery key and exporting the room keys through `KeysApi`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::encryption::{EncryptionApi, RecoveryKey};
use photon_api::keys::{KeysApi, KeysBusy, KeysNotice, KeysVm};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use support::{block_on, signed_in_core};

const KEY: &str = "EsTj 1111 2222 3333 4444 5555 6666 7777 8888";

fn key(text: &str) -> RecoveryKey {
    RecoveryKey::new(text.to_owned())
}

fn client() -> FakeClient {
    FakeClient::new()
        .with_account(support::USER, support::SECRET)
        .with_recovery_key(KEY)
}

/// A core whose session holds its keys.
fn restored(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, token) = signed_in_core(client);
    block_on(core.restore_recovery(&token, key(KEY))).expect("restored");
    (core, token)
}

fn downloads(core: &FakeCore) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("temp dir");
    core.use_downloads(Some(folder.path().to_owned()), Arc::new(|_| Ok(())));
    folder
}

fn files(folder: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder.path())
        .expect("folder")
        .map(|entry| {
            let entry = entry.expect("entry");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

fn notice(core: &FakeCore) -> Option<KeysNotice> {
    core.keys().snapshot().notice.clone()
}

#[test]
fn a_changed_key_comes_back_once_and_the_old_one_stops_working() {
    let (core, token) = restored(&client());
    let change = core.change_recovery_key(&token, None).expect("started");
    assert_eq!(
        core.keys().snapshot().busy,
        Some(KeysBusy::ChangingRecoveryKey)
    );
    let new = block_on(change).expect("a new key");

    assert_eq!(*core.keys().snapshot(), KeysVm::default());
    block_on(core.restore_recovery(&token, key(KEY))).expect_err("the old key is dead");
    block_on(core.restore_recovery(&token, new)).expect("the new key works");
}

#[test]
fn a_session_without_its_keys_has_no_key_to_change() {
    let (core, token) = signed_in_core(&client());
    assert!(core.change_recovery_key(&token, None).is_none());
    assert_eq!(notice(&core), Some(KeysNotice::NoRecovery));
}

#[test]
fn a_change_that_fails_says_so_and_a_second_one_waits() {
    let client = client();
    let (core, token) = restored(&client);
    client.fail_next(Operation::ChangeRecoveryKey, "secret-internal-detail");
    let first = core.change_recovery_key(&token, None).expect("started");
    assert!(core.change_recovery_key(&token, None).is_none());
    assert!(block_on(first).is_none());
    assert_eq!(notice(&core), Some(KeysNotice::ChangeFailed));
    core.clear_keys_notice();
    assert_eq!(notice(&core), None);
}

#[test]
fn an_export_lands_in_downloads_and_never_replaces_an_older_one() {
    let (core, token) = signed_in_core(&client());
    let folder = downloads(&core);
    for name in ["photon-room-keys.txt", "photon-room-keys (1).txt"] {
        let export = core
            .export_room_keys(&token, key("pass"), &key("pass"), None)
            .expect("started");
        block_on(export);
        assert_eq!(notice(&core), Some(KeysNotice::Exported { name: name.into() }));
    }
    assert_eq!(
        files(&folder),
        ["photon-room-keys (1).txt", "photon-room-keys.txt"]
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let file = folder.path().join("photon-room-keys.txt");
        let mode = std::fs::metadata(file).expect("file").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "only this user may read it");
    }
}

#[test]
fn passphrases_that_will_not_do_export_nothing() {
    let (core, token) = signed_in_core(&client());
    let folder = downloads(&core);
    for (passphrase, again, why) in [
        ("", "", KeysNotice::PassphraseMissing),
        ("one", "two", KeysNotice::PassphrasesDiffer),
    ] {
        assert!(
            core.export_room_keys(&token, key(passphrase), &key(again), None)
                .is_none()
        );
        assert_eq!(notice(&core), Some(why));
    }
    assert!(files(&folder).is_empty());
}

#[test]
fn a_build_without_a_folder_says_it_cannot_save() {
    let (core, token) = signed_in_core(&client());
    assert!(
        core.export_room_keys(&token, key("pass"), &key("pass"), None)
            .is_none()
    );
    assert_eq!(notice(&core), Some(KeysNotice::NoFolder));
}

#[test]
fn a_failed_export_leaves_no_file_behind() {
    let client = client();
    let (core, token) = signed_in_core(&client);
    let folder = downloads(&core);
    client.fail_next(Operation::ExportRoomKeys, "disk full");
    let export = core.export_room_keys(&token, key("pass"), &key("pass"), None);
    block_on(export.expect("started"));
    assert_eq!(notice(&core), Some(KeysNotice::ExportFailed));
    assert!(files(&folder).is_empty());
}

#[test]
fn an_export_that_ends_after_sign_out_says_nothing() {
    let (core, token) = signed_in_core(&client());
    let _folder = downloads(&core);
    let export = core.export_room_keys(&token, key("pass"), &key("pass"), None);
    drop(block_on(core.sign_out(token)));
    block_on(export.expect("started"));
    assert_eq!(*core.keys().snapshot(), KeysVm::default());
}

/// A file that starts as an export does, which is all the fake client asks.
fn export(folder: &tempfile::TempDir) -> std::path::PathBuf {
    let file = folder.path().join("from-element.txt");
    std::fs::write(&file, "-----BEGIN MEGOLM SESSION DATA-----\n").expect("written");
    file
}

#[test]
fn an_import_says_how_many_keys_it_brought_or_why_none() {
    let client = client();
    let (core, token) = signed_in_core(&client);
    let folder = tempfile::tempdir().expect("temp dir");
    let file = export(&folder);
    let import = |file: &std::path::Path, passphrase| {
        if let Some(work) = core.import_room_keys(&token, file.to_owned(), key(passphrase)) {
            block_on(work);
        }
        notice(&core)
    };

    let brought = Some(KeysNotice::Imported { new: 1, total: 1 });
    assert_eq!(import(&file, "pass"), brought);
    assert_eq!(import(&file, "wrong"), Some(KeysNotice::WrongPassphrase));
    assert_eq!(import(&file, ""), Some(KeysNotice::FilePassphraseMissing));
    let other = folder.path().join("nothing.txt");
    assert_eq!(import(&other, "pass"), Some(KeysNotice::NotAnExport));
    client.fail_next(Operation::ImportRoomKeys, "secret-internal-detail");
    assert_eq!(import(&file, "pass"), Some(KeysNotice::ImportFailed));
}

#[test]
fn an_import_waits_for_what_runs() {
    let (core, token) = signed_in_core(&client());
    let folder = tempfile::tempdir().expect("temp dir");
    let file = export(&folder);
    let first = core.import_room_keys(&token, file.clone(), key("pass"));
    assert_eq!(core.keys().snapshot().busy, Some(KeysBusy::Importing));
    assert!(core.import_room_keys(&token, file, key("pass")).is_none());
    block_on(first.expect("started"));
}

#[test]
fn an_export_can_be_of_one_room_and_an_empty_one_leaves_no_file() {
    let client = client().with_room(support::room_summary("!a:example.org"), Vec::new());
    let (core, token) = signed_in_core(&client);
    let folder = downloads(&core);
    let export = |room| {
        let room = RoomId::new(room);
        let work = core.export_room_keys(&token, key("pass"), &key("pass"), Some(&room));
        block_on(work.expect("started"));
        notice(&core)
    };
    let nothing = export("!none:example.org");
    assert_eq!(nothing, Some(KeysNotice::NothingToExport));
    assert!(files(&folder).is_empty());
    let name = "photon-room-keys.txt";
    let saved = export("!a:example.org");
    assert_eq!(saved, Some(KeysNotice::Exported { name: name.into() }));
    assert_eq!(files(&folder), [name]);
}
