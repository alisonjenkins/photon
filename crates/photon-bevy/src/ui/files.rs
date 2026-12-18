//! Saving a message's file or picture to the Downloads folder, and opening it from there.
//!
//! [`SaveFileRequested`] fetches the whole file, writes it under a name that never replaces an
//! existing file, and, when asked, opens it with the desktop's default app. Only kinds of file
//! that cannot run code are opened; anything else is saved and the notice says why it was not
//! opened. [`FileNotice`] holds the line the composer shows about the latest save.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures::check_ready};
use elementium_client::{Media, MediaSize};
use photon_core::download_name::safe_name;
use photon_core::saved_file::{Finished, finish, saving_line};

pub use photon_core::saved_file::{OpenFile, write_new};

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::client_port::ClientPortError;
use crate::runtime::AsyncBridge;
use crate::ui::media::Fetched;

/// How long the composer shows a notice about a save, in seconds.
const NOTICE_SECONDS: f64 = 8.0;

/// Ask for a message's file to be saved, and opened too when `open` is set.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SaveFileRequested {
    pub media: Media,
    /// The name the sender gave. Cleaned by [`safe_name`] before use.
    pub name: String,
    pub open: bool,
}

/// The folder files are saved in. `None` where there is none, such as in a browser.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct Downloads {
    pub dir: Option<PathBuf>,
}

impl Default for Downloads {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let dir =
            dirs::download_dir().or_else(|| dirs::home_dir().map(|home| home.join("Downloads")));
        #[cfg(target_arch = "wasm32")]
        let dir = None;
        Self { dir }
    }
}

/// Opens a saved file with the desktop's default app. Tests swap in one that only records.
#[derive(Resource, Clone)]
pub struct FileOpener(pub Arc<OpenFile>);

impl Default for FileOpener {
    fn default() -> Self {
        Self(Arc::new(open_with_desktop))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn open_with_desktop(path: &Path) -> io::Result<()> {
    open::that_detached(path)
}

#[cfg(target_arch = "wasm32")]
fn open_with_desktop(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "opening files is not available in the browser",
    ))
}

/// The line the composer shows about the latest save, such as "Saved notes.pdf to
/// Downloads." Empty when there is nothing to say.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub struct FileNotice {
    pub text: String,
    /// The save failed, so the line reads as a problem.
    pub failed: bool,
    shown_at: f64,
}

impl FileNotice {
    /// Show `text` from `now` (seconds since start) for the usual time. Other actions on a
    /// message, such as copying its link, say how they went here too.
    pub fn show(&mut self, text: String, failed: bool, now: f64) {
        self.text = text;
        self.failed = failed;
        self.shown_at = now;
    }
}

/// Saves being written to disk.
#[derive(Resource, Default)]
struct Writing(Vec<Task<Finished>>);

/// Saves whose bytes are still being fetched.
#[derive(Resource, Default)]
struct Fetching(Vec<Fetch>);

struct Fetch {
    dir: PathBuf,
    requested: String,
    open: bool,
    opener: Arc<OpenFile>,
    reply: Fetched,
}

/// Saving and opening files. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct FilesPlugin;

impl Plugin for FilesPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SaveFileRequested>()
            .init_resource::<Downloads>()
            .init_resource::<FileOpener>()
            .init_resource::<FileNotice>()
            .init_resource::<Writing>()
            .init_resource::<Fetching>()
            .add_systems(
                Update,
                (start_saves, start_writes, finish_saves, expire_notice)
                    .chain()
                    .after(BridgeSet),
            );
    }
}

fn say(notice: &mut FileNotice, time: &Time, text: String, failed: bool) {
    notice.text = text;
    notice.failed = failed;
    notice.shown_at = time.elapsed_secs_f64();
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
#[tracing::instrument(name = "files.save", skip_all)]
fn start_saves(
    mut requests: MessageReader<SaveFileRequested>,
    downloads: Res<Downloads>,
    opener: Res<FileOpener>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    time: Res<Time>,
    mut notice: ResMut<FileNotice>,
    mut fetching: ResMut<Fetching>,
) {
    for request in requests.read() {
        let name = safe_name(&request.name);
        let Some(dir) = downloads.dir.clone() else {
            say(
                &mut notice,
                &time,
                "Saving files isn't available here yet.".to_owned(),
                true,
            );
            continue;
        };
        say(&mut notice, &time, saving_line(&name), false);
        let fetch = client
            .port()
            .fetch_media(request.media.clone(), MediaSize::Full);
        fetching.0.push(Fetch {
            dir,
            requested: request.name.clone(),
            open: request.open,
            opener: Arc::clone(&opener.0),
            reply: bridge.request(fetch),
        });
    }
}

/// Hand each fetched file to a write task off the UI thread.
fn start_writes(mut fetching: ResMut<Fetching>, mut writing: ResMut<Writing>) {
    if fetching.0.is_empty() {
        return;
    }
    for mut fetch in std::mem::take(&mut fetching.0) {
        let fetched = match fetch.reply.try_take() {
            Ok(None) => {
                fetching.0.push(fetch);
                continue;
            }
            Ok(Some(result)) => result,
            // Dropped unfinished: the save fails rather than stay on "Saving…".
            Err(canceled) => Err(ClientPortError::Failed {
                operation: "Fetching the file",
                source: Box::new(canceled),
            }),
        };
        let Fetch {
            dir,
            requested,
            open,
            opener,
            ..
        } = fetch;
        writing.0.push(
            IoTaskPool::get().spawn(finish_off_thread(dir, requested, fetched, open, opener)),
        );
    }
}

/// What the write task runs: the core finishes the save, then the UI is woken, which may be
/// idle, so that "Saving…" gives way to the outcome now and not with the next unrelated frame.
// Async so that the task pool can run it as is.
#[allow(clippy::unused_async)]
async fn finish_off_thread<E: std::fmt::Display>(
    dir: PathBuf,
    requested: String,
    fetched: Result<Vec<u8>, E>,
    open: bool,
    opener: Arc<OpenFile>,
) -> Finished {
    let finished = finish(&dir, &requested, fetched, open, opener.as_ref());
    elementium_platform::ui_wake::request();
    finished
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn finish_saves(mut writing: ResMut<Writing>, time: Res<Time>, mut notice: ResMut<FileNotice>) {
    if writing.0.is_empty() {
        return;
    }
    let mut finished = Vec::new();
    writing.0.retain_mut(|task| {
        check_ready(task).is_none_or(|result| {
            finished.push(result);
            false
        })
    });
    for Finished { text, failed } in finished {
        say(&mut notice, &time, text, failed);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn expire_notice(
    time: Res<Time>,
    mut notice: ResMut<FileNotice>,
    next: Option<ResMut<crate::redraw::NextFrame>>,
) {
    if notice.text.is_empty() {
        return;
    }
    let shown_for = time.elapsed_secs_f64() - notice.shown_at;
    if shown_for > NOTICE_SECONDS {
        notice.text.clear();
    } else if let Some(mut next) = next {
        // Wake to take the notice down even if nothing else happens.
        next.within(Duration::from_secs_f64(NOTICE_SECONDS - shown_for));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::client_port::ClientPortError;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_finished_write_wakes_the_idle_ui() {
        use elementium_platform::ui_wake;
        let dir = tempfile::tempdir().expect("temp dir");
        // The hook is process-wide; a no-op one makes `wakes` count the requests that reach it.
        ui_wake::install(|| {});
        let before = ui_wake::wakes();
        ui_wake::frame_started();

        let finished = bevy::tasks::block_on(finish_off_thread(
            dir.path().to_owned(),
            "a.txt".to_owned(),
            Ok::<_, ClientPortError>(b"one".to_vec()),
            false,
            Arc::new(|_: &Path| Ok(())),
        ));

        assert_eq!(finished.text, "Saved a.txt to Downloads.");
        assert!(dir.path().join("a.txt").is_file());
        assert!(
            ui_wake::wakes() > before,
            "\"Saving…\" stays until a frame is drawn"
        );
    }
}
