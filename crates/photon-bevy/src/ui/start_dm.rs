//! The start-chat dialog: one field for the other person's Matrix user id.
//!
//! Anything can open it with [`OpenStartDmRequested`]; Ctrl+Shift+K does too, and so does the
//! rail's "+" while People is selected. While it is open it holds the keyboard
//! ([`FocusStop::is_start_dm`]): Tab walks the field and the buttons, Enter in the field or on
//! "Start chat" starts the chat, and Escape or "Cancel" closes it. The chat, new or already
//! there, opens and the dialog closes; a refused one leaves the dialog and its text as they
//! were, with the reason.

mod view;

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;

use crate::client_bridge::{ClientHandle, SessionShown, StartDmRequested};
use crate::frontend::ShownRooms;
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};
use photon_api::rooms::RoomsApi;

pub use view::StartDmViewPlugin;

/// Marks the dialog's user id field.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartDmField;

/// Ask for the dialog to open. Ignored while signed out, while the passphrase prompt is up, or
/// while the create-room dialog is open.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct OpenStartDmRequested;

/// Ask for the dialog's user id to be sent: the button, or Enter.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct SubmitStartDm;

/// Ask for the dialog to close without starting anything.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CancelStartDm;

/// The dialog's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct StartDmPlugin;

impl Plugin for StartDmPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenStartDmRequested>()
            .add_message::<SubmitStartDm>()
            .add_message::<CancelStartDm>()
            .init_resource::<Keymap>()
            .add_systems(
                Update,
                (
                    (shortcut_and_escape, open_dialog).chain().before(FocusSet),
                    (handle_keys, submit, cancel, close_when_started)
                        .chain()
                        .after(FocusSet),
                ),
            );
    }
}

fn clear_fields(fields: &mut Query<(Entity, &mut EditableText), With<StartDmField>>) {
    for (_, mut input) in fields.iter_mut() {
        input.clear();
    }
}

fn close(
    panels: &mut OpenPanels,
    focus: &mut UiFocus,
    input: &mut InputFocus,
    fields: &mut Query<(Entity, &mut EditableText), With<StartDmField>>,
) {
    panels.start_dm = false;
    clear_fields(fields);
    if focus.stop.is_start_dm() {
        focus.stop = FocusStop::RoomList;
        input.clear();
    }
}

/// Ctrl+Shift+K opens or closes the dialog; Escape closes it. Runs before the focus model so
/// Escape's move to the room list lands on a screen without the dialog.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn shortcut_and_escape(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    keymap: Res<Keymap>,
    panels: Res<OpenPanels>,
    mut open: MessageWriter<OpenStartDmRequested>,
    mut cancel: MessageWriter<CancelStartDm>,
) {
    let Some(keys) = keys else {
        return;
    };
    let toggle = keymap.just_pressed(Shortcut::StartChat, &keys);
    if panels.start_dm && (toggle || keys.just_pressed(KeyCode::Escape)) {
        cancel.write(CancelStartDm);
    } else if toggle {
        open.write(OpenStartDmRequested);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn open_dialog(
    mut requests: MessageReader<OpenStartDmRequested>,
    shown: Res<SessionShown>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    rooms: ShownRooms,
    client: Res<ClientHandle>,
    mut fields: Query<(Entity, &mut EditableText), With<StartDmField>>,
) {
    if requests.read().count() == 0
        || panels.start_dm
        || panels.create_room
        || panels.device_picker
        || panels.sign_out
        || panels.delete_confirm
        || panels.image_viewer
        || panels.profile
        || panels.members
        || panels.profile_editor
        || panels.emoji_picker
    {
        return;
    }
    if !shown.is_signed_in() || panels.gate != GateStops::Open {
        return;
    }
    panels.start_dm = true;
    if !rooms.state().start_dm.busy {
        client.core().forget_dialog_results();
    }
    clear_fields(&mut fields);
    focus.stop = FocusStop::StartDmUserId;
    match fields.iter().next() {
        Some((entity, _)) => input.set(entity, FocusCause::Navigated),
        None => input.clear(),
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    focus: Res<UiFocus>,
    mut submit: MessageWriter<SubmitStartDm>,
    mut cancel: MessageWriter<CancelStartDm>,
) {
    let Some(keys) = keys else {
        return;
    };
    let enter = keys.just_pressed(KeyCode::Enter);
    let press = enter || keys.just_pressed(KeyCode::Space);
    match focus.stop {
        FocusStop::StartDmUserId if enter => {
            submit.write(SubmitStartDm);
        }
        FocusStop::StartDmSubmit if press => {
            submit.write(SubmitStartDm);
        }
        FocusStop::StartDmCancel if press => {
            cancel.write(CancelStartDm);
        }
        _ => {}
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "start_dm.submit", skip_all)]
fn submit(
    mut submits: MessageReader<SubmitStartDm>,
    panels: Res<OpenPanels>,
    rooms: ShownRooms,
    fields: Query<(Entity, &mut EditableText), With<StartDmField>>,
    mut requests: MessageWriter<StartDmRequested>,
) {
    if submits.read().count() == 0 || !panels.start_dm || rooms.state().start_dm.busy {
        return;
    }
    let user_id = fields
        .iter()
        .next()
        .map(|(_, input)| input.value().to_string())
        .unwrap_or_default();
    // The core refuses a blank id and says why; the homeserver checks the id's shape.
    requests.write(StartDmRequested { user_id });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn cancel(
    mut cancels: MessageReader<CancelStartDm>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut fields: Query<(Entity, &mut EditableText), With<StartDmField>>,
) {
    if cancels.read().count() == 0 || !panels.start_dm {
        return;
    }
    close(&mut panels, &mut focus, &mut input, &mut fields);
}

/// The bridge opens the chat once it is started; the dialog's work is done.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn close_when_started(
    mut rooms: ShownRooms,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut fields: Query<(Entity, &mut EditableText), With<StartDmField>>,
) {
    // Asked before the early return, so this reader keeps up while the dialog is shut.
    let changed = rooms.changed();
    if !panels.start_dm || !changed || rooms.state().start_dm.done.is_none() {
        return;
    }
    close(&mut panels, &mut focus, &mut input, &mut fields);
}
