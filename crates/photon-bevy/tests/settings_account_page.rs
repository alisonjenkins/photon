//! The account page's buttons open the recovery panel and the sign-out card (row 85).
#![cfg(feature = "fake")]
use std::sync::Arc;

use bevy::ecs::message::Messages;
use elementium_client::fake::FakeClient;
use photon_api::settings::Edit;
use photon_core::FakePort;

use photon_bevy::client_bridge::ClientHandle;
use photon_bevy::settings::sections::account::AccountPagePlugin;
use photon_bevy::settings::{SettingEdited, SettingsPlugin};
use photon_bevy::ui::recovery::OpenRecoveryRequested;
use photon_bevy::ui::sign_out::OpenSignOutRequested;
use bevy::prelude::*;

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
            .resource::<photon_bevy::frontend::BevyFrontend>()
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
