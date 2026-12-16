//! Where this run's telemetry goes, told to the core, and the telemetry page's button.
//!
//! The core builds the page. The app reads the endpoint from the environment, where logging
//! starts, and saves the diagnostics when the core asks, since it holds the logs and call
//! details that go in the file.

use bevy::prelude::*;
use photon_api::events::Event;
pub use photon_core::settings::sections::telemetry::ENDPOINT_VARIABLE;

use crate::client_bridge::ClientHandle;
use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
use crate::ui::save_diagnostics::SaveDiagnostics;

/// Where telemetry goes this run, as found at start-up. `None`: it is not sent.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct TelemetryEndpoint(pub Option<String>);

impl TelemetryEndpoint {
    /// The endpoint the environment names, if any.
    #[must_use]
    pub fn from_env() -> Self {
        Self(
            std::env::var(ENDPOINT_VARIABLE)
                .ok()
                .filter(|endpoint| !endpoint.trim().is_empty()),
        )
    }
}

/// Tells the core where telemetry goes, and saves the diagnostics when the page asks.
#[derive(Debug, Default, Clone, Copy)]
pub struct TelemetryPagePlugin;

impl Plugin for TelemetryPagePlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<TelemetryEndpoint>() {
            app.insert_resource(TelemetryEndpoint::from_env());
        }
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.add_message::<SaveDiagnostics>()
            .add_systems(Update, (tell_core, save.after(CoreEventsSet)));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn tell_core(endpoint: Res<TelemetryEndpoint>, client: Option<Res<ClientHandle>>) {
    let Some(client) = client else {
        return;
    };
    if endpoint.is_changed() || client.is_added() {
        client.core().show_telemetry(endpoint.0.as_deref());
    }
}

fn save(mut events: MessageReader<CoreEvent>, mut saves: MessageWriter<SaveDiagnostics>) {
    for CoreEvent(event) in events.read() {
        if *event == Event::SaveDiagnostics {
            saves.write(SaveDiagnostics);
        }
    }
}

#[cfg(all(test, feature = "fake"))]
mod tests {
    use std::sync::Arc;

    use bevy::ecs::message::Messages;
    use elementium_client::fake::FakeClient;
    use photon_api::settings::{Control, Edit};
    use photon_core::FakePort;

    use super::*;
    use crate::frontend::BevyFrontend;
    use crate::settings::{SettingEdited, SettingsPlugin};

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
}
