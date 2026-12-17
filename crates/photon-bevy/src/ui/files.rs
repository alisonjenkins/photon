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
use photon_core::saved_file::{download_failed_line, save_failed_line, saved_line, saving_line};

pub use photon_core::saved_file::{OpenFile, write_new};

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::runtime::AsyncBridge;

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
struct Writing(Vec<(Pending, Task<io::Result<PathBuf>>)>);

#[derive(Debug, Clone)]
struct Pending {
    name: String,
    open: bool,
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
            .add_systems(
                Update,
                (start_saves, finish_saves, expire_notice)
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
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "files.save", skip_all)]
fn start_saves(
    mut requests: MessageReader<SaveFileRequested>,
    downloads: Res<Downloads>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    time: Res<Time>,
    mut notice: ResMut<FileNotice>,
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
        let pending = Pending {
            name: name.clone(),
            open: request.open,
        };
        let fetch = client
            .port()
            .fetch_media(request.media.clone(), MediaSize::Full);
        bridge.spawn(fetch, move |result, world: &mut World| match result {
            Ok(bytes) => {
                let task = IoTaskPool::get().spawn(write_off_thread(dir, name, bytes));
                world.resource_mut::<Writing>().0.push((pending, task));
            }
            Err(error) => {
                tracing::warn!(%error, cause = ?std::error::Error::source(&error), "file not fetched");
                let elapsed = world.resource::<Time>().elapsed_secs_f64();
                let mut notice = world.resource_mut::<FileNotice>();
                notice.text = download_failed_line(&pending.name, &error);
                notice.failed = true;
                notice.shown_at = elapsed;
            }
        });
    }
}

/// What the write task runs: write, then wake the UI, which may be idle, so that "Saving…"
/// gives way to the outcome now and not with the next unrelated frame.
// Async so that the task pool can run it as is.
#[allow(clippy::unused_async)]
async fn write_off_thread(dir: PathBuf, name: String, bytes: Vec<u8>) -> io::Result<PathBuf> {
    let written = write_new(&dir, &name, &bytes);
    elementium_platform::ui_wake::request();
    written
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn finish_saves(
    mut writing: ResMut<Writing>,
    opener: Res<FileOpener>,
    time: Res<Time>,
    mut notice: ResMut<FileNotice>,
) {
    if writing.0.is_empty() {
        return;
    }
    let mut finished = Vec::new();
    writing.0.retain_mut(|(pending, task)| {
        check_ready(task).is_none_or(|result| {
            finished.push((pending.clone(), result));
            false
        })
    });
    for (pending, result) in finished {
        match result {
            Err(error) => {
                tracing::warn!(%error, "file not saved");
                let text = save_failed_line(&pending.name, &error);
                say(&mut notice, &time, text, true);
            }
            Ok(path) => {
                let text = saved_line(&pending.name, &path, pending.open, opener.0.as_ref());
                say(&mut notice, &time, text, false);
            }
        }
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_finished_write_wakes_the_idle_ui() {
        use elementium_platform::ui_wake;
        let dir = tempfile::tempdir().expect("temp dir");
        // The hook is process-wide; a no-op one makes `wakes` count the requests that reach it.
        ui_wake::install(|| {});
        let before = ui_wake::wakes();
        ui_wake::frame_started();

        let written = bevy::tasks::block_on(write_off_thread(
            dir.path().to_owned(),
            "a.txt".to_owned(),
            b"one".to_vec(),
        ))
        .expect("written");

        assert_eq!(written, dir.path().join("a.txt"));
        assert!(
            ui_wake::wakes() > before,
            "\"Saving…\" stays until a frame is drawn"
        );
    }
}
