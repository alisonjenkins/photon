//! The `SessionMetaFile` remembered-homeserver file and its clear path (`session_meta.rs`).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use photon_core::session_meta::SessionMetaFile;

const HOMESERVER: &str = "https://matrix.example.org";

#[test]
fn a_remembered_homeserver_reads_back() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.remember_homeserver(HOMESERVER)
        .expect("the homeserver is remembered");
    assert_eq!(
        file.last_homeserver().as_deref(),
        Some(HOMESERVER),
        "the remembered homeserver did not read back"
    );
}

#[test]
fn nothing_remembered_reads_as_no_homeserver() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    assert_eq!(
        file.last_homeserver(),
        None,
        "a homeserver was read where none was remembered"
    );
}

#[test]
fn the_remembered_homeserver_is_stored_beside_the_session_file() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.remember_homeserver(HOMESERVER)
        .expect("the homeserver is remembered");
    let stored = std::fs::read_to_string(dir.path().join("last-homeserver"))
        .expect("the homeserver file sits beside the session file");
    assert_eq!(stored, HOMESERVER, "the stored homeserver text differs");
}

#[test]
fn a_remembered_homeserver_is_trimmed_before_it_is_stored() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.remember_homeserver("  https://matrix.example.org \n")
        .expect("the homeserver is remembered");
    assert_eq!(
        file.last_homeserver().as_deref(),
        Some(HOMESERVER),
        "surrounding whitespace survived the round trip"
    );
}

#[test]
fn a_stored_blank_homeserver_reads_as_no_homeserver() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    std::fs::write(dir.path().join("last-homeserver"), " \n\t ").expect("write");
    assert_eq!(
        file.last_homeserver(),
        None,
        "a whitespace-only stored homeserver read as a server"
    );
    std::fs::write(dir.path().join("last-homeserver"), "").expect("write");
    assert_eq!(
        file.last_homeserver(),
        None,
        "an empty stored homeserver read as a server"
    );
}

#[test]
fn clearing_removes_the_saved_session_file() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    std::fs::write(file.path(), b"{}").expect("the session file is written");
    assert!(file.path().exists(), "the session file was not written");
    file.clear().expect("the session file is cleared");
    assert!(
        !file.path().exists(),
        "clear left the saved session file on disk"
    );
    assert!(
        file.load()
            .expect("a cleared file is not an error")
            .is_none(),
        "a cleared session still loads"
    );
}

#[test]
fn clearing_with_nothing_saved_succeeds() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.clear().expect("clearing nothing is not an error");
}

#[test]
fn clearing_keeps_the_remembered_homeserver() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.remember_homeserver(HOMESERVER)
        .expect("the homeserver is remembered");
    std::fs::write(file.path(), b"{}").expect("the session file is written");
    file.clear().expect("the session file is cleared");
    assert_eq!(
        file.last_homeserver().as_deref(),
        Some(HOMESERVER),
        "clear forgot the remembered homeserver"
    );
}

#[test]
fn a_port_gives_back_the_homeserver_of_the_last_sign_in() {
    use photon_core::client_port::{RealPort, RealPortConfig, SessionPort};

    let dir = tempfile::tempdir().expect("a temp dir");
    let file = SessionMetaFile::new(dir.path().join("session.json"));
    file.remember_homeserver(HOMESERVER)
        .expect("the homeserver is remembered");
    let port = RealPort::new(RealPortConfig {
        secrets: std::sync::Arc::new(photon_platform::fake::FakeSecretStore::default()),
        store: dir.path().join("store"),
        device_name: "Photon".to_owned(),
        session_file: Some(file),
        proxy: photon_core::proxy::ProxySettings::system(),
    })
    .expect("a port");
    assert_eq!(port.last_homeserver().as_deref(), Some(HOMESERVER));
}
