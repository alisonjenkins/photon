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

#[cfg(all(test, feature = "fake"))]
mod tests {
    use std::sync::Arc;

    use bevy::ecs::message::Messages;
    use elementium_client::fake::FakeClient;
    use photon_api::settings::Edit;
    use photon_core::FakePort;

    use super::*;
    use crate::client_bridge::ClientHandle;
    use crate::settings::{SettingEdited, SettingsPlugin};

    fn opened<M: Message>(app: &App) -> usize {
        let messages = app.world().resource::<Messages<M>>();
        messages.get_cursor().read(messages).count()
    }

    #[test]
    fn the_account_buttons_open_the_recovery_panel_and_the_sign_out_card() {
        let mut app = App::new();
        app.add_plugins((SettingsPlugin, AccountPagePlugin))
            .insert_resource(ClientHandle::new(Arc::new(
                FakePort::new(FakeClient::new()),
            )));
        app.update();
        assert!(
            app.world()
                .resource::<crate::frontend::BevyFrontend>()
                .shown_settings()
                .page("account")
                .is_some(),
            "the core's account page is shown"
        );

        app.world_mut().write_message(SettingEdited {
            page: "account",
            row: "recovery",
            edit: Edit::Action("open-recovery"),
        });
        app.world_mut().write_message(SettingEdited {
            page: "account",
            row: "sign-out",
            edit: Edit::Action("sign-out"),
        });
        app.update();
        app.update();

        assert_eq!(opened::<OpenRecoveryRequested>(&app), 1);
        assert_eq!(opened::<OpenSignOutRequested>(&app), 1);
    }
}
