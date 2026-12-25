//! Shows each [`ShowNotification`] through the desktop's notification service. On Linux and
//! the BSDs a click opens the room and raises the window.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::window::{PrimaryWindow, Window};
use photon_native::notify::{DesktopNotifier, Notice, Notifier};

use super::ShowNotification;
use crate::client_bridge::OpenRoomRequested;

/// The notifier, and the room ids of clicked notifications, sent from its waiting threads.
#[derive(Resource)]
struct Clicks {
    notifier: Box<dyn Notifier>,
    receiver: Mutex<Receiver<String>>,
}

/// Shows notifications on the desktop. Needs the window plugins for the raise on click.
#[derive(Debug, Default, Clone, Copy)]
pub struct DesktopNotificationsPlugin;

impl Plugin for DesktopNotificationsPlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = channel();
        let notifier = DesktopNotifier::new(Arc::new(move |room_id, _| {
            if sender.send(room_id).is_err() {
                tracing::debug!("the app closed before the notification was clicked");
            } else {
                photon_platform::ui_wake::request();
            }
        }));
        app.insert_resource(Clicks {
            notifier: Box::new(notifier),
            receiver: Mutex::new(receiver),
        })
        .add_systems(Update, (deliver, open_clicked));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn deliver(mut shows: MessageReader<ShowNotification>, clicks: Res<Clicks>) {
    for show in shows.read() {
        clicks.notifier.show(Notice {
            room_id: show.room_id.clone(),
            title: show.title.clone(),
            body: show.body.clone(),
            // Only the iced window does it.
            can_mark_read: false,
            can_reply: false,
        });
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn open_clicked(
    clicks: Res<Clicks>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
    mut opens: MessageWriter<OpenRoomRequested>,
) {
    let clicked: Vec<String> = clicks
        .receiver
        .lock()
        .map(|receiver| receiver.try_iter().collect())
        .unwrap_or_default();
    let Some(room_id) = clicked.into_iter().last() else {
        return;
    };
    tracing::info!(%room_id, "opening the room from a notification");
    opens.write(OpenRoomRequested { room_id });
    for mut window in &mut windows {
        window.focused = true;
    }
}
