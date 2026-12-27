//! The room list panel (T079): rooms with their names and unread counts, navigable by
//! keyboard (FR-005). Choosing a room sends an [`OpenRoomRequested`].
//!
//! The selection is a room id, not an index, so it follows a room when the list reorders and
//! is dropped when the room goes away. The logic ([`RoomListPlugin`]) has no rendering; the
//! view ([`RoomListViewPlugin`]) draws rows on a texture-backed panel.
//!
//! The spaces rail picks which rooms the list shows: People (direct messages), Home, or one
//! space. The core keeps which entry is shown (`NavigationApi`). Up and Down walk that slice;
//! Ctrl+Up and Ctrl+Down walk the rail.
//!
//! Keys apply while the focus model ([`UiFocus`]) is on the room list. From anywhere, the
//! keymap's room shortcuts (Alt+Up and Alt+Down, with Shift for unread rooms) open the room
//! above or below the open one (`NavigationApi::step_room`).

mod view;

use std::sync::Arc;

use photon_api::navigation::{NavVm, NavigationApi, RoomStep};
use photon_api::rooms::RoomsApi;

/// The Bevy GUI's room list as a [`RoomListView`]: it keeps what the core last showed it.
#[derive(Debug, Default)]
pub struct RoomListPanel {
    rows: Arc<[RoomRow]>,
    state: RoomsVm,
    nav: Arc<NavVm>,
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

    /// The rail and the slice of the list it shows, as the core last handed them over.
    #[must_use]
    pub fn nav(&self) -> &NavVm {
        &self.nav
    }

    /// The rows the rail shows, in list order.
    #[must_use]
    pub fn visible(&self) -> Vec<&RoomRow> {
        visible_rows(&self.rows, &self.nav)
    }

    /// Keep the core's rail. Shared, not copied.
    pub fn show_nav(&mut self, nav: Arc<NavVm>) {
        self.nav = nav;
        self.generation = self.generation.wrapping_add(1);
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
    fn show_rooms(&mut self, rows: &Arc<[RoomRow]>, state: &RoomsVm) {
        self.rows = Arc::clone(rows);
        self.state.clone_from(state);
        self.generation = self.generation.wrapping_add(1);
    }
}

use bevy::prelude::*;
use photon_api::frontend::RoomListView;
use photon_api::rooms::{RoomRow, RoomsVm};

use crate::call::controls::ControlsStatus;
use crate::client_bridge::{ClientHandle, OpenRoomRequested, SessionShown};
use crate::frontend::{BevyFrontend, ShownCall};
use crate::ui::call_bar::view_model;
use crate::ui::fit::PlacedChat;
use crate::ui::focus::{FocusSet, FocusStop, GateStops, OpenPanels, UiFocus};
use crate::ui::keymap::{Keymap, Shortcut};

pub use photon_core::room_label::{badge_count, is_unread, row_label};
pub use photon_core::room_panel::{call_member_names as call_names, room_list_shown};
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
    let index = moved_index(rooms.len(), current, nav)?;
    rooms.get(index).map(std::borrow::Borrow::borrow)
}

/// The index `nav` moves to from `current` in a list of `len`, as [`moved_to`] moves.
#[must_use]
pub fn moved_index(len: usize, current: Option<usize>, nav: RoomNav) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (nav, current) {
        (RoomNav::Activate | RoomNav::RailUp | RoomNav::RailDown, _) => return None,
        (RoomNav::First, _) | (RoomNav::Down, None) => 0,
        (RoomNav::Last, _) | (RoomNav::Up, None) => last,
        (RoomNav::Down, Some(index)) => index.saturating_add(1).min(last),
        (RoomNav::Up, Some(index)) => index.saturating_sub(1),
    })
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
        || panels.profile
        || panels.members
        || panels.profile_editor
}

/// The room list logic: key mapping and navigation. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct RoomListPlugin;

impl Plugin for RoomListPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RoomNav>()
            .init_resource::<RoomSelection>()
            .init_resource::<Keymap>()
            .add_message::<OpenRoomRequested>()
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
    shown: Res<SessionShown>,
    mut nav: MessageWriter<RoomNav>,
) {
    if !shown.is_signed_in() || focus.stop != FocusStop::RoomList {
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

/// The rows `nav` shows, in list order.
#[must_use]
pub fn visible_rows<'a>(rows: &'a [RoomRow], nav: &NavVm) -> Vec<&'a RoomRow> {
    nav.visible
        .iter()
        .filter_map(|id| rows.iter().find(|row| &row.id == id))
        .collect()
}

/// The room shortcuts: open the room above or below the open one, in the list the rail shows.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn step_rooms(
    keys: Res<ButtonInput<KeyCode>>,
    keymap: Res<Keymap>,
    (shown, panels): (Res<SessionShown>, Res<OpenPanels>),
    client: Option<Res<ClientHandle>>,
    mut selection: ResMut<RoomSelection>,
    mut opens: MessageWriter<OpenRoomRequested>,
) {
    let Some(client) = client else {
        return;
    };
    if !shown.is_signed_in() || a_card_holds_the_keys(&panels) {
        return;
    }
    let Some(step) = ROOM_STEPS
        .iter()
        .find_map(|&(shortcut, step)| keymap.just_pressed(shortcut, &keys).then_some(step))
    else {
        return;
    };
    if let Some(room) = client.core().step_room(step) {
        selection.room_id = Some(room.to_string());
        opens.write(OpenRoomRequested {
            room_id: room.to_string(),
        });
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn navigate(
    mut nav: MessageReader<RoomNav>,
    client: Option<Res<ClientHandle>>,
    mut selection: ResMut<RoomSelection>,
    mut open: MessageWriter<OpenRoomRequested>,
) {
    let Some(client) = client else {
        nav.clear();
        return;
    };
    let core = client.core();
    for action in nav.read() {
        match action {
            RoomNav::RailUp | RoomNav::RailDown => {
                core.move_rail(*action == RoomNav::RailDown);
            }
            RoomNav::Activate => {
                if let Some(id) = selection.room_id.clone() {
                    open.write(OpenRoomRequested { room_id: id });
                }
            }
            RoomNav::Up | RoomNav::Down | RoomNav::First | RoomNav::Last => {
                let shown = core.navigation().snapshot();
                keep_in_view(&shown, &mut selection);
                let rows = core.room_list().snapshot();
                let visible = visible_rows(&rows, &shown);
                if let Some(room) = moved_to(&visible, selection.room_id.as_deref(), *action) {
                    selection.room_id = Some(room.id.to_string());
                }
            }
        }
    }
    keep_in_view(&core.navigation().snapshot(), &mut selection);
}

/// A room the shown entry no longer holds cannot stay selected. Writes only on a change, so
/// change detection stays quiet.
fn keep_in_view(nav: &NavVm, selection: &mut ResMut<RoomSelection>) {
    if let Some(id) = &selection.room_id
        && !nav.visible.iter().any(|room| room.as_str() == id)
    {
        selection.room_id = None;
    }
}

/// A joined room row with nothing unread and no call, for unit tests.
#[cfg(test)]
pub(crate) fn test_row(id: &str, name: &str) -> RoomRow {
    RoomRow::new(photon_api::RoomId::new(id), name)
}
