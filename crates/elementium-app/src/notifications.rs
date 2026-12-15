//! Notifications for new messages in rooms the user is not reading.
//!
//! The core's [`photon_core::notifications::NotificationWatch`] decides what notifies; this
//! plugin feeds it the room list and the room being read in a focused window, and writes a
//! [`ShowNotification`] for each notice.
//!
//! The settings screen's [`NotificationPrefs`] turns them off.
//!
//! Showing them is the platform's job: [`DesktopNotificationsPlugin`] on desktop.

#[cfg(not(target_arch = "wasm32"))]
mod desktop;

use bevy::prelude::*;
use bevy::window::Window;
use photon_api::timeline::NotificationKind;

use crate::client_bridge::{AuthState, BridgeSet, RoomOpenState, RoomsState};
use crate::settings::sections::notifications::NotificationPrefs;

#[cfg(not(target_arch = "wasm32"))]
pub use desktop::DesktopNotificationsPlugin;
pub use photon_core::notifications::{INVITED, MENTIONED, ONE_MESSAGE, unread_line};

/// One notification to show.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct ShowNotification {
    /// The room to open when the notification is clicked.
    pub room_id: String,
    pub title: String,
    pub body: String,
}

/// Someone mentioned the user in `room_id`, a room they are not reading. Written whether or not
/// desktop notifications are on, for anything else that reacts to a mention (the mention sound).
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct Mentioned {
    pub room_id: String,
}

/// The rooms as last seen, to tell what is new.
#[derive(Resource, Debug, Default)]
pub struct NotificationWatch(photon_core::notifications::NotificationWatch);

/// Watches the room list. No rendering, no platform calls.
#[derive(Debug, Default, Clone, Copy)]
pub struct NotificationPlugin;

impl Plugin for NotificationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ShowNotification>()
            .add_message::<Mentioned>()
            .init_resource::<NotificationWatch>()
            .add_systems(Update, watch_rooms.after(BridgeSet));
    }
}

/// The room the user is reading: open, in a window that has focus. Without a window there is
/// no one reading.
fn reading<'a>(open: &'a RoomOpenState, windows: &Query<&Window>) -> Option<&'a str> {
    if !windows.iter().any(|window| window.focused) {
        return None;
    }
    match open {
        RoomOpenState::Open(room) => Some(room.room_id.as_str()),
        RoomOpenState::Invited { room_id } => Some(room_id.as_str()),
        RoomOpenState::Idle | RoomOpenState::Opening { .. } | RoomOpenState::Failed { .. } => None,
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn watch_rooms(
    auth: Res<AuthState>,
    rooms: Res<RoomsState>,
    open: Res<RoomOpenState>,
    windows: Query<&Window>,
    prefs: Option<Res<NotificationPrefs>>,
    mut watch: ResMut<NotificationWatch>,
    (mut shows, mut mentions): (MessageWriter<ShowNotification>, MessageWriter<Mentioned>),
) {
    // Turned off in settings: the rooms are still watched, so turning it back on does not
    // replay what came in meanwhile.
    let enabled = prefs.is_none_or(|prefs| prefs.desktop);
    if !matches!(*auth, AuthState::SignedIn(_)) {
        if watch.0.is_primed() {
            watch.0.reset();
        }
        return;
    }
    if !rooms.loaded || !rooms.is_changed() {
        return;
    }
    for notice in watch.0.observe(&rooms.rooms, reading(&open, &windows)) {
        let room_id = notice.room.as_str().to_owned();
        if notice.kind == NotificationKind::Mention {
            mentions.write(Mentioned {
                room_id: room_id.clone(),
            });
        }
        if enabled {
            shows.write(ShowNotification {
                room_id,
                title: notice.title,
                body: notice.body,
            });
        }
    }
}
