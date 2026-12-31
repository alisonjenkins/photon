//! Saving a file to a folder and the lines that say how it went, with no GUI.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use photon_core::saved_file::{
    Finished, download_failed_line, finish, save_failed_line, saved_line, saving_line, write_new,
};

#[test]
fn writing_never_replaces_a_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let first = write_new(dir.path(), "a.txt", b"one").expect("first");
    let second = write_new(dir.path(), "a.txt", b"two").expect("second");
    assert_eq!(first, dir.path().join("a.txt"));
    assert_eq!(second, dir.path().join("a (1).txt"));
    assert_eq!(std::fs::read(&first).expect("read"), b"one");
    assert_eq!(std::fs::read(&second).expect("read"), b"two");
}

#[test]
fn the_folder_is_made_when_missing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let nested = dir.path().join("a").join("b");
    let path = write_new(&nested, "n.txt", b"x").expect("written");
    assert_eq!(path, nested.join("n.txt"));
}

#[cfg(unix)]
#[test]
fn a_saved_file_cannot_be_run() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_new(dir.path(), "a.sh", b"x").expect("written");
    let mode = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0);
}

#[cfg(windows)]
#[test]
fn a_file_from_somebody_else_is_marked_as_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let done = finish(dir.path(), "a.txt", Ok::<_, io::Error>(b"x".to_vec()), false, &|_| Ok(()));
    assert!(!done.failed);
    let mark = std::fs::read_to_string(dir.path().join("a.txt:Zone.Identifier")).expect("marked");
    assert!(mark.contains("ZoneId=3"));
    assert_eq!(std::fs::read(dir.path().join("a.txt")).expect("read"), b"x");

    let own = write_new(dir.path(), "own.txt", b"x").expect("written");
    let mut mark = own.into_os_string();
    mark.push(":Zone.Identifier");
    assert!(std::fs::metadata(mark).is_err());
}

#[test]
fn every_variant_taken_is_an_error_naming_the_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
    for n in 1..=999 {
        std::fs::write(dir.path().join(format!("a ({n}).txt")), b"x").unwrap();
    }
    let error = write_new(dir.path(), "a.txt", b"y").expect_err("no free name");
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert!(error.to_string().contains("a.txt"));
}

fn open_recording(
    opened: &Mutex<Vec<PathBuf>>,
) -> impl Fn(&Path) -> io::Result<()> + Send + Sync + '_ {
    |path| {
        opened.lock().unwrap().push(path.to_owned());
        Ok(())
    }
}

#[test]
fn saving_without_opening_only_says_where() {
    let opened = Mutex::new(Vec::new());
    let line = saved_line(
        "notes.pdf",
        Path::new("/d/notes.pdf"),
        false,
        &open_recording(&opened),
    );
    assert_eq!(line, "Saved notes.pdf to Downloads.");
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn the_line_names_the_variant_that_was_written() {
    let opened = Mutex::new(Vec::new());
    let line = saved_line(
        "notes.pdf",
        Path::new("/d/notes (1).pdf"),
        false,
        &open_recording(&opened),
    );
    assert_eq!(line, "Saved notes (1).pdf to Downloads.");
}

#[test]
fn opening_opens_harmless_kinds_only() {
    let log = Mutex::new(Vec::new());
    let opener = open_recording(&log);
    assert_eq!(
        saved_line("photo.png", Path::new("/d/photo.png"), true, &opener),
        "Opened photo.png."
    );
    assert_eq!(
        saved_line("install.sh", Path::new("/d/install.sh"), true, &opener),
        "Saved install.sh to Downloads. Photon doesn't open this kind of file."
    );
    assert_eq!(*log.lock().unwrap(), [PathBuf::from("/d/photo.png")]);
}

#[test]
fn a_failed_open_keeps_the_file_and_says_why() {
    let opener = |_: &Path| Err(io::Error::other("no app"));
    let line = saved_line("photo.png", Path::new("/d/photo.png"), true, &opener);
    assert_eq!(
        line,
        "Saved photo.png to Downloads, but couldn't open it: no app"
    );
}

#[test]
fn progress_and_failure_lines_name_the_file_and_the_cause() {
    assert_eq!(saving_line("a.pdf"), "Saving a.pdf…");
    assert_eq!(
        download_failed_line("a.pdf", &"server down"),
        "Couldn't download a.pdf: server down"
    );
    assert_eq!(
        save_failed_line("a.pdf", &"disk full"),
        "Couldn't save a.pdf: disk full"
    );
}

fn finish_with(
    dir: &Path,
    requested: &str,
    fetched: Result<Vec<u8>, &str>,
    open: bool,
    opened: &Mutex<Vec<PathBuf>>,
) -> Finished {
    finish(dir, requested, fetched, open, &open_recording(opened))
}

#[test]
fn a_name_cannot_leave_the_downloads_folder() {
    let dir = tempfile::tempdir().expect("temp dir");
    let opened = Mutex::new(Vec::new());
    let done = finish_with(
        dir.path(),
        "../../escape.txt",
        Ok(b"x".to_vec()),
        false,
        &opened,
    );
    assert_eq!(done.text, "Saved escape.txt to Downloads.");
    assert!(!done.failed);
    assert!(dir.path().join("escape.txt").is_file());
}

#[test]
fn a_failed_download_says_so_and_writes_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let opened = Mutex::new(Vec::new());
    let done = finish_with(dir.path(), "notes.pdf", Err("server down"), true, &opened);
    assert_eq!(done.text, "Couldn't download notes.pdf: server down");
    assert!(done.failed);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn a_finished_save_never_replaces_and_opens_harmless_kinds_only() {
    let dir = tempfile::tempdir().expect("temp dir");
    let opened = Mutex::new(Vec::new());
    let first = finish_with(dir.path(), "photo.png", Ok(b"1".to_vec()), true, &opened);
    let second = finish_with(dir.path(), "photo.png", Ok(b"2".to_vec()), false, &opened);
    let script = finish_with(dir.path(), "run.sh", Ok(b"3".to_vec()), true, &opened);
    assert_eq!(first.text, "Opened photo.png.");
    assert_eq!(second.text, "Saved photo (1).png to Downloads.");
    assert!(script.text.ends_with("doesn't open this kind of file."));
    assert_eq!(*opened.lock().unwrap(), [dir.path().join("photo.png")]);
}

#[test]
fn a_folder_that_cannot_be_written_says_so_without_the_contents() {
    let dir = tempfile::tempdir().expect("temp dir");
    let blocked = dir.path().join("file");
    std::fs::write(&blocked, b"x").unwrap();
    let opened = Mutex::new(Vec::new());
    let done = finish_with(&blocked, "a.pdf", Ok(b"secret".to_vec()), false, &opened);
    assert!(
        done.text.starts_with("Couldn't save a.pdf: "),
        "{}",
        done.text
    );
    assert!(!done.text.contains("secret"));
    assert!(done.failed);
}

#[test]
fn a_name_the_system_refuses_is_an_error_and_is_not_tried_under_other_names() {
    let dir = tempfile::tempdir().expect("temp dir");
    let error = write_new(dir.path(), "bad\0name.txt", b"x").expect_err("a NUL byte is refused");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("read").count(),
        0,
        "nothing is written"
    );
}
