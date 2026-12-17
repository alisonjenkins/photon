//! The room list panel (T079): rooms with their names and unread counts, navigable by
//! keyboard (FR-005). Choosing a room sends an [`OpenRoomRequested`].
//!
//! The selection is a room id, not an index, so it follows a room when the list reorders and
//! is dropped when the room goes away. The logic ([`RoomListPlugin`]) has no rendering; the
//! view ([`RoomListViewPlugin`]) draws rows on a texture-backed panel.
//!
//! The spaces rail ([`rail`]) picks which rooms the list shows: People (direct messages),
//! Home, or one space. Up and Down walk that slice; Ctrl+Up and Ctrl+Down walk the rail.
//!
//! Keys apply while the focus model ([`UiFocus`]) is on the room list. From anywhere, the
//! keymap's room shortcuts (Alt+Up and Alt+Down, with Shift for unread rooms) open the room
//! above or below the open one ([`step_room`]).

pub mod rail;
mod view;

/// The Bevy GUI's room list as a [`RoomListView`]: it keeps what the core last showed it.
#[derive(Debug, Default)]
pub struct RoomListPanel {
    rows: Vec<RoomRow>,
    state: RoomsVm,
    generation: u64,
}

impl RoomListPanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The rows the core last handed over.
    #[must_use]
    pub fn rows(&self) -> &[RoomRow] {
        &self.rows
    }

    /// The state the core last handed over.
    #[must_use]
    pub const fn state(&self) -> &RoomsVm {
        &self.state
    }

    /// Changes each time the core hands over a snapshot. Systems compare it with the one they
    /// last drew: the frontend resource is written every frame of a call, so Bevy's change
    /// detection cannot tell them.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl RoomListView for RoomListPanel {
    fn show_rooms(&mut self, rows: &[RoomRow], state: &RoomsVm) {
        rows.clone_into(&mut self.rows);
        self.state.clone_from(state);
        self.generation = self.generation.wrapping_add(1);
    }
}

use bevy::prelude::*;
use photon_api::frontend::RoomListView;
use photon_api::rooms::{RoomRow, RoomsVm};

use crate::call::controls::ControlsStatus;
use crate::client_bridge::{AuthState, OpenRoomRequested, RoomOpenState};
use crate::frontend::ShownRooms;
use crate::frontend::{BevyFrontend, ShownCall};
use crate::ui::call_bar::open_room_id;
use crate::ui::call_bar::view_model;
use crate::ui::fit::PlacedChat;
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};
use rail::{RailSelection, rail_entries, rail_moved, visible_rooms};

pub use photon_core::room_label::{badge_count, is_unread, row_label};
pub use photon_core::room_step::{RoomStep, step_room};
pub use view::RoomListViewPlugin;

/// A keyboard action on the room list.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomNav {
    Up,
    Down,
    First,
    Last,
    /// Open the selected room.
    Activate,
    /// Show the rail entry above the current one.
    RailUp,
    /// Show the rail entry below the current one.
    RailDown,
}

/// The room the user has highlighted.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct RoomSelection {
    pub room_id: Option<String>,
}

/// Whether the room list shows: while signed in, and in a call only when the window keeps room
/// for it beside the stage.
#[must_use]
pub const fn room_list_shown(signed_in: bool, in_call: bool, room_beside_call: bool) -> bool {
    signed_in && (!in_call || room_beside_call)
}

/// The names listed under a room with a call going: each person's display name, or the
/// local part of their id when they have none. Empty when no call is going.
#[must_use]
pub fn call_names(room: &RoomRow) -> Vec<String> {
    room.call
        .iter()
        .map(|person| person.name.to_string())
        .collect()
}

/// The room `nav` moves the selection to, or `None` when the list is empty or `nav` is
/// [`RoomNav::Activate`] or a rail move. Moving past either end stops there.
#[must_use]
pub fn moved_to<'a, R: std::borrow::Borrow<RoomRow>>(
    rooms: &'a [R],
    selected: Option<&str>,
    nav: RoomNav,
) -> Option<&'a RoomRow> {
    let current = selected.and_then(|id| {
        rooms
            .iter()
            .position(|room| room.borrow().id.as_str() == id)
    });
    let last = rooms.len().checked_sub(1)?;
    let index = match (nav, current) {
        (RoomNav::Activate | RoomNav::RailUp | RoomNav::RailDown, _) => return None,
        (RoomNav::First, _) | (RoomNav::Down, None) => 0,
        (RoomNav::Last, _) | (RoomNav::Up, None) => last,
        (RoomNav::Down, Some(index)) => index.saturating_add(1).min(last),
        (RoomNav::Up, Some(index)) => index.saturating_sub(1),
    };
    rooms.get(index).map(std::borrow::Borrow::borrow)
}

/// The room shortcuts and the step each takes.
const ROOM_STEPS: [(Shortcut, RoomStep); 4] = [
    (Shortcut::PreviousRoom, RoomStep::Previous),
    (Shortcut::NextRoom, RoomStep::Next),
    (Shortcut::PreviousUnreadRoom, RoomStep::PreviousUnread),
    (Shortcut::NextUnreadRoom, RoomStep::NextUnread),
];

/// Whether a card that holds the keyboard is open, so the room shortcuts leave it alone.
const fn a_card_holds_the_keys(panels: &OpenPanels) -> bool {
    !matches!(panels.gate, GateStops::Open)
        || panels.create_room
        || panels.start_dm
        || panels.room_switcher
        || panels.device_picker
        || panels.sign_out
        || panels.delete_confirm
        || panels.emoji_picker
        || panels.image_viewer
}

/// The room list logic: key mapping and navigation. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct RoomListPlugin;

impl Plugin for RoomListPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RoomNav>()
            .init_resource::<RoomSelection>()
            .init_resource::<RoomOpenState>()
            .init_resource::<Keymap>()
            .add_message::<OpenRoomRequested>()
            .init_resource::<RailSelection>()
            .init_resource::<BevyFrontend>()
            .init_resource::<ControlsStatus>()
            .init_resource::<OpenPanels>()
            .add_systems(
                Update,
                (
                    hide_in_a_call.before(FocusSet),
                    step_rooms
                        .after(FocusSet)
                        .run_if(resource_exists::<ButtonInput<KeyCode>>),
                    (
                        keys_to_nav.run_if(resource_exists::<ButtonInput<KeyCode>>),
                        navigate,
                    )
                        .chain()
                        .after(FocusSet),
                ),
            );
    }
}

/// The call bar's call takes the room list's side of the screen, or the user hid it; its stop
/// goes with it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn hide_in_a_call(
    call: ShownCall,
    controls: Res<ControlsStatus>,
    placed: Option<Res<PlacedChat>>,
    mut panels: ResMut<OpenPanels>,
) {
    // The user can hide it too.
    let hidden = view_model(call.vm(), &controls).is_some()
        || placed.is_some_and(|placed| !placed.0.rooms_shown);
    if panels.room_list_hidden != hidden {
        panels.room_list_hidden = hidden;
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn keys_to_nav(
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<UiFocus>,
    auth: Res<AuthState>,
    mut nav: MessageWriter<RoomNav>,
) {
    if !matches!(*auth, AuthState::SignedIn(_)) || focus.stop != FocusStop::RoomList {
        return;
    }
    // Alt with an arrow is a room shortcut ([`step_rooms`]), not a move in the list.
    if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) {
        return;
    }
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let (up, down) = if ctrl {
        (RoomNav::RailUp, RoomNav::RailDown)
    } else {
        (RoomNav::Up, RoomNav::Down)
    };
    for (key, action) in [
        (KeyCode::ArrowUp, up),
        (KeyCode::ArrowDown, down),
        (KeyCode::Home, RoomNav::First),
        (KeyCode::End, RoomNav::Last),
        (KeyCode::Enter, RoomNav::Activate),
    ] {
        if keys.just_pressed(key) {
            nav.write(action);
        }
    }
}

/// The room shortcuts: open the room above or below the open one, in the list the rail shows.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn step_rooms(
    keys: Res<ButtonInput<KeyCode>>,
    keymap: Res<Keymap>,
    (auth, panels, open): (Res<AuthState>, Res<OpenPanels>, Res<RoomOpenState>),
    (rooms, rail): (ShownRooms, Res<RailSelection>),
    mut selection: ResMut<RoomSelection>,
    mut opens: MessageWriter<OpenRoomRequested>,
) {
    if !matches!(*auth, AuthState::SignedIn(_)) || a_card_holds_the_keys(&panels) {
        return;
    }
    let Some(step) = ROOM_STEPS
        .iter()
        .find_map(|&(shortcut, step)| keymap.just_pressed(shortcut, &keys).then_some(step))
    else {
        return;
    };
    let visible = visible_rooms(rooms.rows(), &rail.entry);
    if let Some(room) = step_room(&visible, open_room_id(&open), step) {
        tracing::debug!(?step, "room shortcut");
        selection.room_id = Some(room.id.to_string());
        opens.write(OpenRoomRequested {
            room_id: room.id.to_string(),
        });
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn navigate(
    mut nav: MessageReader<RoomNav>,
    rooms: ShownRooms,
    mut rail: ResMut<RailSelection>,
    mut selection: ResMut<RoomSelection>,
    mut open: MessageWriter<OpenRoomRequested>,
) {
    for action in nav.read() {
        match action {
            RoomNav::RailUp | RoomNav::RailDown => {
                let down = *action == RoomNav::RailDown;
                let next = rail_moved(&rail_entries(rooms.rows()), &rail.entry, down);
                rail.set_if_neq(RailSelection { entry: next });
            }
            RoomNav::Activate => {
                if let Some(id) = selection.room_id.clone() {
                    open.write(OpenRoomRequested { room_id: id });
                }
            }
            RoomNav::Up | RoomNav::Down | RoomNav::First | RoomNav::Last => {
                keep_in_view(rooms.rows(), &mut rail, &mut selection);
                let visible = visible_rooms(rooms.rows(), &rail.entry);
                if let Some(room) = moved_to(&visible, selection.room_id.as_deref(), *action) {
                    selection.room_id = Some(room.id.to_string());
                }
            }
        }
    }
    keep_in_view(rooms.rows(), &mut rail, &mut selection);
}

/// A space that left the rail falls back to Home, and a room the shown entry no longer holds
/// cannot stay selected. Writes only on a change, so change detection stays quiet.
fn keep_in_view(
    rooms: &[RoomRow],
    rail: &mut ResMut<RailSelection>,
    selection: &mut ResMut<RoomSelection>,
) {
    if !rail_entries(rooms).contains(&rail.entry) {
        rail.entry = rail::RailEntry::Home;
    }
    if let Some(id) = &selection.room_id
        && !visible_rooms(rooms, &rail.entry)
            .iter()
            .any(|room| room.id.as_str() == id)
    {
        selection.room_id = None;
    }
}

/// A joined room row with nothing unread and no call, for unit tests.
#[cfg(test)]
pub(crate) fn test_row(id: &str, name: &str) -> RoomRow {
    use photon_api::RoomId;
    use photon_api::rooms::{Membership, RoomKind, UnreadBadge};

    RoomRow {
        edit_room: None,
        moderate: None,
        id: RoomId::new(id),
        name: name.into(),
        membership: Membership::Joined,
        kind: RoomKind::Room,
        unread: UnreadBadge::None,
        mentions: 0,
        avatar: None,
        call: [].into(),
        order_key: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::room_list_shown;

    #[test]
    fn the_room_list_stays_beside_a_call_when_the_window_has_room() {
        assert!(room_list_shown(true, false, false));
        assert!(room_list_shown(true, true, true));
        assert!(!room_list_shown(true, true, false));
        assert!(!room_list_shown(false, false, true));
    }
}
