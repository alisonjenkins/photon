//! Looking at files by their path before they are attached.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used)]

use std::path::Path;

use photon_native::files::MAX_ATTACH_BYTES;
use photon_native::files::find_file;
use photon_native::files::read_file;

fn why(path: &Path) -> Option<String> {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let found = runtime.block_on(find_file(path.to_owned()));
    found.err().map(|error| error.to_string())
}

#[test]
fn a_file_is_found_with_its_size_and_read() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("notes.txt");
    std::fs::write(&path, b"hello").expect("written");
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let found = runtime.block_on(find_file(path.clone())).expect("found");
    assert_eq!((found.filename.as_str(), found.bytes), ("notes.txt", 5));
    let read = runtime.block_on(read_file(path)).expect("read");
    assert_eq!(read.bytes, b"hello");
}

#[test]
fn folders_devices_large_and_missing_files_are_refused() {
    let folder = tempfile::tempdir().expect("a folder");
    assert!(why(folder.path()).is_some());
    assert!(why(Path::new("/dev/zero")).is_some(), "it would be read for ever");
    assert!(why(&folder.path().join("missing")).is_some());
    let large = folder.path().join("large");
    let file = std::fs::File::create(&large).expect("made");
    file.set_len(MAX_ATTACH_BYTES + 1).expect("sized");
    assert!(why(&large).is_some_and(|why| why.contains("too large")));
}
