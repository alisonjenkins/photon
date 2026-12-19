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
use elementium_client::Media;
use photon_api::media::{MediaApi, MediaFailed, MediaKey, SavedFile};
use photon_core::download_name::safe_name;

pub use photon_core::saved_file::{OpenFile, write_new};

use crate::client_bridge::{BridgeSet, ClientHandle};
use crate::client_port::ClientPortError;
use crate::runtime::{AsyncBridge, Reply};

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

/// Saves under way: each one's reply from the core, which fetches and writes the file.
#[derive(Resource, Default)]
struct Saving(Vec<Save>);

struct Save {
    /// The name the sender gave, for the line if the reply never comes.
    requested: String,
    open: bool,
    reply: Reply<Result<SavedFile, MediaFailed>>,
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
            .init_resource::<Saving>()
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
    mut saving: ResMut<Saving>,
) {
    for request in requests.read() {
        // The core saves where the platform says; the resources are the platform's say.
        client
            .core()
            .use_downloads(downloads.dir.clone(), Arc::clone(&opener.0));
        let key = MediaKey::new(request.media.key());
        match client.core().save_file(&key, &request.name) {
            Err(failed) => say(&mut notice, &time, failed.to_string(), true),
            Ok(work) => {
                say(
                    &mut notice,
                    &time,
                    client.core().saving_line(&request.name),
                    false,
                );
                saving.0.push(Save {
                    requested: request.name.clone(),
                    open: request.open,
                    reply: bridge.request(work),
                });
            }
        }
    }
}

/// What to say once the core has saved a file, and whether it reads as a problem.
fn outcome(
    core: &crate::client_bridge::AppCore,
    saved: Result<SavedFile, MediaFailed>,
    open: bool,
) -> (String, bool) {
    match saved {
        Err(failed) => (failed.to_string(), failed.is_save_failure()),
        Ok(file) if !open => (file.saved_line(), false),
        Ok(file) => match core.open_saved(&file) {
            Ok(()) => (file.opened_line(), false),
            Err(failed) => (failed.to_string(), failed.is_save_failure()),
        },
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn finish_saves(
    mut saving: ResMut<Saving>,
    client: Res<ClientHandle>,
    time: Res<Time>,
    mut notice: ResMut<FileNotice>,
) {
    if saving.0.is_empty() {
        return;
    }
    let mut finished = Vec::new();
    for mut save in std::mem::take(&mut saving.0) {
        let saved = match save.reply.try_take() {
            Ok(None) => {
                saving.0.push(save);
                continue;
            }
            Ok(Some(result)) => result,
            // Dropped unfinished: the save fails rather than stay on "Saving…".
            Err(canceled) => Err(MediaFailed::Download {
                name: safe_name(&save.requested).into(),
                cause: ClientPortError::Failed {
                    operation: "Fetching the file",
                    source: Box::new(canceled),
                }
                .to_string()
                .into(),
            }),
        };
        finished.push(outcome(client.core(), saved, save.open));
    }
    for (text, failed) in finished {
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
