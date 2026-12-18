//! The session-metadata file IO the core uses to remember the signed-in account (runtime.rs).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use photon_core::runtime::{read_session_meta, remove_session_meta, write_session_meta};

#[test]
fn a_missing_session_meta_file_reads_as_nothing_saved() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let read = read_session_meta(&dir.path().join("session.json"))
        .expect("a file that was never saved is not an error");
    assert_eq!(read, None, "a missing file read as saved bytes");
}

#[test]
fn a_session_meta_path_that_cannot_be_read_is_an_error() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let read = read_session_meta(dir.path());
    assert!(
        read.is_err(),
        "a directory read as session metadata reported {read:?}"
    );
}

#[test]
fn removing_saved_session_meta_forgets_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("session.json");
    write_session_meta(&path, b"{}").expect("the metadata is written");
    assert_eq!(
        read_session_meta(&path).expect("the metadata reads back"),
        Some(b"{}".to_vec()),
        "the saved metadata did not read back"
    );
    remove_session_meta(&path).expect("the saved metadata is removed");
    assert_eq!(
        read_session_meta(&path).expect("the path reads after removal"),
        None,
        "removed metadata is still there"
    );
}

#[test]
fn removing_session_meta_that_was_never_saved_succeeds() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let result = remove_session_meta(&dir.path().join("session.json"));
    assert!(
        result.is_ok(),
        "removing a file that was never saved reported {result:?}"
    );
}

#[test]
fn removing_a_path_that_is_not_a_file_is_an_error() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let result = remove_session_meta(dir.path());
    assert!(
        result.is_err(),
        "removing a directory as session metadata reported {result:?}"
    );
}
