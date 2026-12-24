//! The contract of [`MediaApi`]: pictures decoded within limits and shared, and files saved
//! to Downloads without replacing another and opened only when their kind is safe.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::{Contract, Failures, expect_eq};
use crate::media::{MediaApi, MediaFailed, MediaKey, PictureSize, PictureState};
use crate::session::BoxFuture;

/// Paths the subject's opener was asked to open.
pub type Opened = Arc<Mutex<Vec<PathBuf>>>;

/// A core to test, plus what the contract cannot say: running a future, files at the client,
/// and a Downloads folder.
pub trait MediaSubject: MediaApi {
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// Put `bytes` at the client as the file `key`.
    fn serve(&self, key: &str, bytes: Vec<u8>);
    /// The bytes of a PNG `width` by `height` pixels.
    fn png(&self, width: u32, height: u32) -> Vec<u8>;
    /// Give the core a fresh, empty Downloads folder and an opener that records into
    /// `opened`. Returns the folder.
    fn use_downloads(&self, opened: Opened) -> PathBuf;
}

/// Run the checks every `MediaApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn media_contract<C: MediaSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: MediaSubject>() -> Contract<C> {
    Contract::new("media")
        .check("a_picture_arrives_decoded", arrives_decoded)
        .check("a_large_picture_shrinks_to_its_size", shrinks)
        .check("a_missing_picture_fails", missing_fails)
        .check("bytes_that_are_no_picture_fail", not_a_picture)
        .check("a_held_picture_is_fetched_once", held_once)
        .check("a_dropped_picture_is_fetched_again", dropped_again)
        .check("a_saved_file_lands_in_downloads", saved_lands)
        .check("a_saved_file_never_replaces_another", never_replaces)
        .check("a_name_cannot_leave_the_folder", name_stays_inside)
        .check("without_a_folder_nothing_is_saved", no_folder)
        .check("a_failed_download_writes_nothing", failed_download)
        .check("only_harmless_kinds_open", only_harmless_open)
        .check("a_saved_file_is_shown_in_its_folder", shown_in_folder)
}

const KEY: &str = "mxc://example.org/picture";

fn load<C: MediaSubject>(
    subject: &C,
    key: &str,
    size: PictureSize,
) -> Result<PictureState, String> {
    let request = subject.picture(&MediaKey::new(key), size);
    let load = request
        .load
        .ok_or("a first request for a picture has work to run")?;
    subject.block_on(load);
    Ok((*request.state.snapshot()).clone())
}

fn ready<C: MediaSubject>(
    subject: &C,
    key: &str,
    size: PictureSize,
) -> Result<(u32, u32, usize), String> {
    match load(subject, key, size)? {
        PictureState::Ready(picture) => Ok((picture.width, picture.height, picture.rgba.len())),
        other => Err(format!("expected a ready picture, got {other:?}")),
    }
}

fn arrives_decoded<C: MediaSubject>(subject: &C) -> Result<(), String> {
    subject.serve(KEY, subject.png(40, 30));
    let request = subject.picture(&MediaKey::new(KEY), PictureSize::Thumbnail);
    expect_eq(
        "before it runs",
        &*request.state.snapshot(),
        &PictureState::Loading,
    )?;
    let Some(work) = request.load else {
        return Err("no work to run".to_owned());
    };
    subject.block_on(work);
    match &*request.state.snapshot() {
        PictureState::Ready(picture) => {
            expect_eq("size", &(picture.width, picture.height), &(40, 30))?;
            expect_eq("pixels", &picture.rgba.len(), &(40 * 30 * 4))
        }
        other => Err(format!("expected a ready picture, got {other:?}")),
    }
}

fn shrinks<C: MediaSubject>(subject: &C) -> Result<(), String> {
    subject.serve("mxc://example.org/wide", subject.png(2048, 1024));
    expect_eq(
        "thumbnail",
        &ready(subject, "mxc://example.org/wide", PictureSize::Thumbnail)?.0,
        &1024,
    )?;
    subject.serve("mxc://example.org/avatar", subject.png(200, 100));
    let (width, height, _) = ready(subject, "mxc://example.org/avatar", PictureSize::Avatar)?;
    expect_eq("avatar", &(width, height), &(96, 48))
}

fn missing_fails<C: MediaSubject>(subject: &C) -> Result<(), String> {
    match load(subject, "mxc://example.org/none", PictureSize::Thumbnail)? {
        PictureState::Failed(MediaFailed::Fetch { .. }) => Ok(()),
        other => Err(format!("expected a failed fetch, got {other:?}")),
    }
}

fn not_a_picture<C: MediaSubject>(subject: &C) -> Result<(), String> {
    subject.serve(KEY, b"not a picture".to_vec());
    match load(subject, KEY, PictureSize::Thumbnail)? {
        PictureState::Failed(MediaFailed::Decode { .. }) => Ok(()),
        other => Err(format!("expected a failed decode, got {other:?}")),
    }
}

fn held_once<C: MediaSubject>(subject: &C) -> Result<(), String> {
    subject.serve(KEY, subject.png(8, 8));
    let first = subject.picture(&MediaKey::new(KEY), PictureSize::Thumbnail);
    let again = subject.picture(&MediaKey::new(KEY), PictureSize::Thumbnail);
    if !Arc::ptr_eq(&first.state, &again.state) {
        return Err("the same picture got two states".to_owned());
    }
    if again.load.is_some() {
        return Err("the second request would fetch it again".to_owned());
    }
    let other_size = subject.picture(&MediaKey::new(KEY), PictureSize::Avatar);
    if Arc::ptr_eq(&first.state, &other_size.state) || other_size.load.is_none() {
        return Err("another size shares the first's state".to_owned());
    }
    Ok(())
}

fn dropped_again<C: MediaSubject>(subject: &C) -> Result<(), String> {
    subject.serve(KEY, subject.png(8, 8));
    drop(subject.picture(&MediaKey::new(KEY), PictureSize::Thumbnail));
    let again = subject.picture(&MediaKey::new(KEY), PictureSize::Thumbnail);
    if again.load.is_none() {
        return Err("a picture nobody holds was kept".to_owned());
    }
    Ok(())
}

fn save<C: MediaSubject>(
    subject: &C,
    key: &str,
    name: &str,
) -> Result<Result<crate::media::SavedFile, MediaFailed>, String> {
    let work = subject
        .save_file(&MediaKey::new(key), name)
        .map_err(|error| format!("refused at once: {error}"))?;
    Ok(subject.block_on(work))
}

fn saved_lands<C: MediaSubject>(subject: &C) -> Result<(), String> {
    let dir = subject.use_downloads(Opened::default());
    subject.serve("mxc://example.org/file", b"one".to_vec());
    let saved = save(subject, "mxc://example.org/file", "notes.txt")?
        .map_err(|error| format!("not saved: {error}"))?;
    expect_eq("name", &saved.name(), &"notes.txt")?;
    expect_eq("folder", &saved.path().parent(), &Some(dir.as_path()))?;
    expect_eq(
        "line",
        &saved.saved_line(),
        &"Saved notes.txt to Downloads.".to_owned(),
    )?;
    expect_eq(
        "saving line",
        &subject.saving_line("notes.txt"),
        &"Saving notes.txt…".to_owned(),
    )?;
    expect_eq("files still on their way", &subject.downloads().snapshot().len(), &0)?;
    expect_eq(
        "contents",
        &std::fs::read(saved.path()).map_err(|error| error.to_string())?,
        &b"one".to_vec(),
    )
}

fn never_replaces<C: MediaSubject>(subject: &C) -> Result<(), String> {
    let dir = subject.use_downloads(Opened::default());
    subject.serve("mxc://example.org/a", b"first".to_vec());
    subject.serve("mxc://example.org/b", b"second".to_vec());
    let first = save(subject, "mxc://example.org/a", "notes.txt")?
        .map_err(|error| format!("first not saved: {error}"))?;
    let second = save(subject, "mxc://example.org/b", "notes.txt")?
        .map_err(|error| format!("second not saved: {error}"))?;
    expect_eq("second name", &second.name(), &"notes (1).txt")?;
    expect_eq(
        "first kept",
        &std::fs::read(first.path()).map_err(|error| error.to_string())?,
        &b"first".to_vec(),
    )?;
    expect_eq("folder", &second.path().parent(), &Some(dir.as_path()))
}

fn name_stays_inside<C: MediaSubject>(subject: &C) -> Result<(), String> {
    let dir = subject.use_downloads(Opened::default());
    subject.serve(KEY, b"x".to_vec());
    let saved =
        save(subject, KEY, "../../escape.txt")?.map_err(|error| format!("not saved: {error}"))?;
    expect_eq("folder", &saved.path().parent(), &Some(dir.as_path()))?;
    expect_eq("name", &saved.name(), &"escape.txt")
}

fn no_folder<C: MediaSubject>(subject: &C) -> Result<(), String> {
    subject.serve(KEY, b"x".to_vec());
    match subject.save_file(&MediaKey::new(KEY), "a.txt") {
        Err(MediaFailed::NoDownloads) => Ok(()),
        Err(other) => Err(format!("expected no folder, got {other:?}")),
        Ok(_) => Err("saved with nowhere to save to".to_owned()),
    }
}

fn failed_download<C: MediaSubject>(subject: &C) -> Result<(), String> {
    let dir = subject.use_downloads(Opened::default());
    match save(subject, "mxc://example.org/none", "a.txt")? {
        Err(MediaFailed::Download { name, .. }) => expect_eq("name", &&*name, &"a.txt")?,
        other => return Err(format!("expected a failed download, got {other:?}")),
    }
    let left = std::fs::read_dir(dir)
        .map_err(|error| error.to_string())?
        .count();
    expect_eq("files written", &left, &0)
}

fn shown_in_folder<C: MediaSubject>(subject: &C) -> Result<(), String> {
    let opened = Opened::default();
    let dir = subject.use_downloads(Arc::clone(&opened));
    subject.serve(KEY, b"x".to_vec());
    // A kind that is not opened can still be shown.
    let script =
        save(subject, KEY, "run.sh")?.map_err(|error| format!("not saved: {error}"))?;
    subject
        .show_saved(&script)
        .map_err(|error| format!("not shown: {error}"))?;
    let shown = opened
        .lock()
        .map_err(|error| error.to_string())?
        .last()
        .cloned();
    expect_eq("shown", &shown, &Some(dir))
}

fn only_harmless_open<C: MediaSubject>(subject: &C) -> Result<(), String> {
    let opened = Opened::default();
    let _ = subject.use_downloads(Arc::clone(&opened));
    subject.serve("mxc://example.org/doc", b"x".to_vec());
    let doc = save(subject, "mxc://example.org/doc", "notes.pdf")?
        .map_err(|error| format!("not saved: {error}"))?;
    subject
        .open_saved(&doc)
        .map_err(|error| format!("a pdf is refused: {error}"))?;
    expect_eq("opened", &opened.lock().map_or(0, |paths| paths.len()), &1)?;
    expect_eq("line", &doc.opened_line(), &"Opened notes.pdf.".to_owned())?;
    let script = save(subject, "mxc://example.org/doc", "run.sh")?
        .map_err(|error| format!("not saved: {error}"))?;
    match subject.open_saved(&script) {
        Err(MediaFailed::WontOpen { .. }) => {}
        other => return Err(format!("a script was opened or misreported: {other:?}")),
    }
    expect_eq(
        "still one",
        &opened.lock().map_or(0, |paths| paths.len()),
        &1,
    )
}
