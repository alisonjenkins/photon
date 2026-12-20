//! The account page's buttons.
//!
//! The core builds the page. When the user presses one of its buttons the core asks for a
//! surface, and this opens the existing recovery panel or sign-out card, which take over from
//! the settings screen.

use bevy::prelude::*;
use photon_api::events::{Event, Surface};

use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
use crate::ui::recovery::OpenRecoveryRequested;
use crate::ui::sign_out::OpenSignOutRequested;

/// Opens what the account page's buttons ask for.
#[derive(Debug, Default, Clone, Copy)]
pub struct AccountPagePlugin;

impl Plugin for AccountPagePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.add_message::<OpenRecoveryRequested>()
            .add_message::<OpenSignOutRequested>()
            .add_systems(Update, open.after(CoreEventsSet));
    }
}

fn open(
    mut events: MessageReader<CoreEvent>,
    mut recovery: MessageWriter<OpenRecoveryRequested>,
    mut sign_out: MessageWriter<OpenSignOutRequested>,
) {
    for CoreEvent(event) in events.read() {
        match event {
            Event::Open(Surface::Recovery) => {
                recovery.write(OpenRecoveryRequested);
            }
            Event::Open(Surface::SignOut) => {
                sign_out.write(OpenSignOutRequested);
            }
            _ => {}
        }
    }
}
