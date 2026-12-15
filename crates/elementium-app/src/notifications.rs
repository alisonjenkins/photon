//! Notifications for new messages in rooms the user is not reading.
//!
//! The core decides what notifies, from the room list and the room being read while the app
//! has focus, and pushes each notice as [`Event::Notify`]. This plugin writes a
//! [`ShowNotification`] for each one.
//!
//! The settings screen's [`NotificationPrefs`] turns them off.
//!
//! Showing them is the platform's job: [`DesktopNotificationsPlugin`] on desktop.

#[cfg(not(target_arch = "wasm32"))]
mod desktop;

use bevy::prelude::*;
use photon_api::events::Event;
use photon_api::timeline::NotificationKind;

use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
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

/// Shows the core's notices. No rendering, no platform calls.
#[derive(Debug, Default, Clone, Copy)]
pub struct NotificationPlugin;

impl Plugin for NotificationPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.add_message::<ShowNotification>()
            .add_message::<Mentioned>()
            .add_systems(Update, show_notices.after(CoreEventsSet));
    }
}

/// A notification for each notice the core pushed. Turned off in settings, the core still
/// watches the rooms, so turning it back on does not replay what came in meanwhile.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn show_notices(
    mut events: MessageReader<CoreEvent>,
    prefs: Option<Res<NotificationPrefs>>,
    mut shows: MessageWriter<ShowNotification>,
    mut mentions: MessageWriter<Mentioned>,
) {
    let enabled = prefs.is_none_or(|prefs| prefs.desktop);
    for CoreEvent(event) in events.read() {
        let Event::Notify(notice) = event else {
            continue;
        };
        let room_id = notice.room.as_str().to_owned();
        if notice.kind == NotificationKind::Mention {
            mentions.write(Mentioned {
                room_id: room_id.clone(),
            });
        }
        if enabled {
            shows.write(ShowNotification {
                room_id,
                title: notice.title.clone(),
                body: notice.body.clone(),
            });
        }
    }
}
