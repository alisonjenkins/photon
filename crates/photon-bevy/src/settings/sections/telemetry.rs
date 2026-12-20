//! Where this run's telemetry goes, told to the core, and the telemetry page's button.
//!
//! The core builds the page. The app reads the endpoint from the environment, where logging
//! starts, and saves the diagnostics when the core asks, since it holds the logs and call
//! details that go in the file.

use bevy::prelude::*;
use photon_api::events::Event;
pub use photon_api::settings::TELEMETRY_ENDPOINT_VARIABLE as ENDPOINT_VARIABLE;
use photon_api::settings::SettingsApi as _;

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
