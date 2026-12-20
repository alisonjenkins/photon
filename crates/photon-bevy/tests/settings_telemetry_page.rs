//! The telemetry page shows where this run sends telemetry, and its button saves the
//! diagnostics (row 85).
#![cfg(feature = "fake")]
use std::sync::Arc;

use bevy::ecs::message::Messages;
use elementium_client::fake::FakeClient;
use photon_api::settings::{Control, Edit};
use photon_core::FakePort;

use bevy::prelude::*;
use photon_bevy::client_bridge::ClientHandle;
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::settings::sections::telemetry::{TelemetryEndpoint, TelemetryPagePlugin};
use photon_bevy::settings::{SettingEdited, SettingsPlugin};
use photon_bevy::ui::save_diagnostics::SaveDiagnostics;

fn app_sending_to(endpoint: Option<&str>) -> App {
    let mut app = App::new();
    app.insert_resource(TelemetryEndpoint(endpoint.map(str::to_owned)))
        .add_plugins((SettingsPlugin, TelemetryPagePlugin))
        .insert_resource(ClientHandle::new(Arc::new(
            FakePort::new(FakeClient::new()),
        )));
    app.update();
    app.update();
    app
}

fn sending(app: &App) -> Option<Control> {
    app.world()
        .resource::<BevyFrontend>()
        .shown_settings()
        .page("telemetry")
        .and_then(|page| page.rows.iter().find(|row| row.id == "otlp"))
        .map(|row| row.control.clone())
}

#[test]
fn the_page_shows_the_endpoint_the_app_read_or_that_sending_is_off() {
    let on = app_sending_to(Some("http://127.0.0.1:4318"));
    assert_eq!(
        sending(&on),
        Some(Control::Value("http://127.0.0.1:4318".to_owned()))
    );
    assert_eq!(
        sending(&app_sending_to(None)),
        Some(Control::Value("Off".to_owned()))
    );
}

#[test]
fn the_save_button_saves_the_diagnostics() {
    let mut app = app_sending_to(None);
    app.world_mut().write_message(SettingEdited {
        page: "telemetry",
        row: "diagnostics",
        edit: Edit::Action("save"),
    });
    app.update();
    app.update();

    let saves = app.world().resource::<Messages<SaveDiagnostics>>();
    assert_eq!(saves.get_cursor().read(saves).count(), 1);
}
