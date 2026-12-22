//! The room switcher: a card over everything that lists the rooms, for moving between them
//! while a call has the room list's side of the screen. It works out of a call too.
//!
//! Ctrl+K opens or closes it. While it is open it holds the keyboard
//! ([`FocusStop::RoomSwitcher`]): Up, Down, Home and End move the highlight, Enter opens the
//! highlighted room and closes the card, and Escape closes it without switching. Opening a room
//! leaves any call where it is; the call bar's Ctrl+Shift+H goes back to the call's room.

mod view;

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use photon_api::navigation::{NavigationApi, SwitcherVm};

use crate::client_bridge::{ClientHandle, OpenRoomRequested, SessionShown};
use crate::frontend::ShownRooms;
use crate::frontend::{BevyFrontend, ShownCall};
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};
use crate::ui::room_list::{RoomNav, moved_index};

pub use view::{RoomSwitcherViewPlugin, window_start};

/// Ask for the switcher to open. Ignored while signed out, while the passphrase prompt is up,
/// or while another dialog is open.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct OpenRoomSwitcherRequested;

/// Ask for the switcher to close without switching.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CloseRoomSwitcher;

/// The rooms the switcher lists, as the core gave them, and the one it has highlighted.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct RoomSwitcher {
    pub selected: Option<String>,
    pub listed: SwitcherVm,
}

impl RoomSwitcher {
    /// Where the highlight is among the listed rows.
    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_deref()?;
        self.listed
            .rows
            .iter()
            .position(|row| row.room.as_str() == selected)
    }
}

/// The switcher's logic. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct RoomSwitcherPlugin;

impl Plugin for RoomSwitcherPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenRoomSwitcherRequested>()
            .add_message::<CloseRoomSwitcher>()
            .add_message::<OpenRoomRequested>()
            .init_resource::<Keymap>()
            .init_resource::<RoomSwitcher>()
            .init_resource::<BevyFrontend>()
            .add_systems(
                Update,
                (
                    (shortcut_and_escape, close_switcher, open_switcher)
                        .chain()
                        .before(FocusSet),
                    handle_keys.after(FocusSet),
                ),
            );
    }
}

fn close(panels: &mut OpenPanels, focus: &mut UiFocus, input: &mut InputFocus) {
    panels.room_switcher = false;
    if focus.stop == FocusStop::RoomSwitcher {
        focus.stop = FocusStop::RoomList;
        input.clear();
    }
}

/// Ctrl+K opens or closes the switcher; Escape closes it. Runs before the focus model so
/// Escape's move lands on a screen without the card.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn shortcut_and_escape(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    keymap: Res<Keymap>,
    panels: Res<OpenPanels>,
    mut open: MessageWriter<OpenRoomSwitcherRequested>,
    mut cancel: MessageWriter<CloseRoomSwitcher>,
) {
    let Some(keys) = keys else {
        return;
    };
    let toggle = keymap.just_pressed(Shortcut::QuickSwitcher, &keys);
    if panels.room_switcher && (toggle || keys.just_pressed(KeyCode::Escape)) {
        cancel.write(CloseRoomSwitcher);
    } else if toggle {
        open.write(OpenRoomSwitcherRequested);
    }
}

/// A close request, or signing out under the card, closes it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn close_switcher(
    mut closes: MessageReader<CloseRoomSwitcher>,
    shown: Res<SessionShown>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
) {
    let asked = closes.read().count() > 0;
    let signed_out = !shown.is_signed_in();
    if panels.room_switcher && (asked || signed_out) {
        close(&mut panels, &mut focus, &mut input);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn open_switcher(
    mut requests: MessageReader<OpenRoomSwitcherRequested>,
    shown: Res<SessionShown>,
    client: Option<Res<ClientHandle>>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut switcher: ResMut<RoomSwitcher>,
) {
    if requests.read().count() == 0 || panels.room_switcher {
        return;
    }
    let Some(client) = client else {
        return;
    };
    if !shown.is_signed_in()
        || panels.gate != GateStops::Open
        || panels.create_room
        || panels.start_dm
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
    panels.room_switcher = true;
    let listed = client.core().switcher("");
    switcher.selected = listed.first.as_ref().map(ToString::to_string);
    switcher.listed = listed;
    focus.stop = FocusStop::RoomSwitcher;
    input.clear();
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "room_switcher.keys", skip_all)]
#[allow(clippy::too_many_arguments)]
fn handle_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    (mut rooms, mut call): (ShownRooms, ShownCall),
    client: Option<Res<ClientHandle>>,
    mut panels: ResMut<OpenPanels>,
    mut focus: ResMut<UiFocus>,
    mut input: ResMut<InputFocus>,
    mut switcher: ResMut<RoomSwitcher>,
    mut opens: MessageWriter<OpenRoomRequested>,
) {
    let Some(keys) = keys else {
        return;
    };
    // Both asked every frame, so neither misses a change while the card is shut.
    let (rooms_changed, call_changed) = (rooms.changed(), call.changed());
    if !panels.room_switcher || focus.stop != FocusStop::RoomSwitcher {
        return;
    }
    if let Some(client) = client
        && (rooms_changed || call_changed)
    {
        let listed = client.core().switcher("");
        if switcher.listed != listed {
            switcher.listed = listed;
        }
    }
    if keys.just_pressed(KeyCode::Enter) {
        if let Some(room_id) = switcher.selected.clone() {
            tracing::info!(%room_id, "room switched");
            opens.write(OpenRoomRequested { room_id });
        }
        close(&mut panels, &mut focus, &mut input);
        return;
    }
    for (key, nav) in [
        (KeyCode::ArrowUp, RoomNav::Up),
        (KeyCode::ArrowDown, RoomNav::Down),
        (KeyCode::Home, RoomNav::First),
        (KeyCode::End, RoomNav::Last),
    ] {
        if keys.just_pressed(key)
            && let Some(at) =
                moved_index(switcher.listed.rows.len(), switcher.selected_index(), nav)
            && let Some(row) = switcher.listed.rows.get(at)
            && switcher.selected.as_deref() != Some(row.room.as_str())
        {
            switcher.selected = Some(row.room.to_string());
        }
    }
}
