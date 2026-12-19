//! Attaching a file to the open room.
//!
//! The composer's "Attach" button or Ctrl+Shift+U opens the desktop's file chooser. The
//! chosen file is read and handed to the bridge as a [`SendFileRequested`]; the composer's
//! notice shows "Sending..." and any failure. Closing the chooser without a file does nothing.
//! The browser build has no chooser yet and says so.

use bevy::prelude::*;

use crate::client_bridge::{
    BridgeSet, OutgoingState, RoomOpenState, SendFileRequested, ThreadState,
};
use crate::client_port::ClientPortError;
use crate::runtime::{AsyncBridge, Reply};
use crate::ui::keymap::{Keymap, Shortcut};
pub use photon_native::files::{ChosenFile, MAX_ATTACH_BYTES};
use photon_native::files::choose_file;

/// Ask for the file chooser to open for the room that is open now.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct OpenAttachRequested;

/// Whether the file chooser is open. A second request while it is open is ignored.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AttachState {
    pub choosing: bool,
}

/// The chooser's answer still to come, with where the file goes.
#[derive(Resource, Debug, Default)]
struct Choosing(Option<Chooser>);

#[derive(Debug)]
struct Chooser {
    room_id: String,
    thread_root: Option<String>,
    reply: Reply<Result<Option<ChosenFile>, ClientPortError>>,
}

/// The attach shortcut and the file chooser. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct AttachPlugin;

impl Plugin for AttachPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenAttachRequested>()
            .init_resource::<AttachState>()
            .init_resource::<Choosing>()
            .init_resource::<Keymap>()
            .add_systems(Update, (shortcut, open_chooser).chain())
            // The bridge reads `SendFileRequested` in `BridgeSet`, in the same frame.
            .add_systems(Update, take_chosen_file.before(BridgeSet));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn shortcut(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    keymap: Res<Keymap>,
    mut open: MessageWriter<OpenAttachRequested>,
) {
    let Some(keys) = keys else {
        return;
    };
    if keymap.just_pressed(Shortcut::Upload, &keys) {
        open.write(OpenAttachRequested);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "attach.open_chooser", skip_all)]
fn open_chooser(
    mut requests: MessageReader<OpenAttachRequested>,
    room: Res<RoomOpenState>,
    thread: Res<ThreadState>,
    mut state: ResMut<AttachState>,
    mut outgoing: ResMut<OutgoingState>,
    mut choosing: ResMut<Choosing>,
    bridge: Res<AsyncBridge>,
) {
    if requests.read().count() == 0 || state.choosing || outgoing.in_flight {
        return;
    }
    let RoomOpenState::Open(room) = &*room else {
        return;
    };
    let room_id = room.room_id.clone();
    // Chosen while a thread is open, the file is a reply in it, as typed text would be.
    let thread_root = thread.root_in(&room_id);
    state.choosing = true;
    outgoing.error = None;
    choosing.0 = Some(Chooser {
        room_id,
        thread_root,
        reply: bridge.request(choose_file()),
    });
}

/// Hand the chosen file to the bridge once the chooser answers.
fn take_chosen_file(
    mut choosing: ResMut<Choosing>,
    mut state: ResMut<AttachState>,
    mut outgoing: ResMut<OutgoingState>,
    mut sends: MessageWriter<SendFileRequested>,
) {
    let Some(chooser) = choosing.0.as_mut() else {
        return;
    };
    let result = match chooser.reply.try_take() {
        Ok(None) => return,
        Ok(Some(result)) => Some(result),
        Err(_) => None,
    };
    let Some(Chooser {
        room_id,
        thread_root,
        ..
    }) = choosing.0.take()
    else {
        return;
    };
    state.choosing = false;
    match result {
        Some(Ok(Some(file))) => {
            sends.write(SendFileRequested {
                room_id,
                thread_root,
                filename: file.filename,
                bytes: file.bytes,
            });
        }
        Some(Ok(None)) => tracing::debug!("file chooser closed without a file"),
        Some(Err(error)) => {
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "no file attached");
            outgoing.error = Some(error);
        }
        None => tracing::warn!("file chooser dropped before it answered"),
    }
}
