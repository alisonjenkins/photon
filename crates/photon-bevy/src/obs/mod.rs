//! Sharing what OBS makes (spec 012): OBS streams over WHIP to an endpoint on this machine,
//! and the call carries its H.264 and Opus as the screen share and its audio, unchanged.
//!
//! [`ObsWhipShared`] holds what the user chose (on or off, the port, the stream key) where both
//! the settings page and the call can reach it: the page writes it, and the provider reads it
//! each time a share is asked for, so a change applies to the next share without a restart.
//! The provider (`provider`) is native only, Linux for now: a browser page cannot listen on a
//! port.

#[cfg(target_os = "linux")]
pub mod provider;

#[cfg(target_os = "linux")]
use std::sync::Arc;

#[cfg(target_os = "linux")]
use bevy::prelude::*;
#[cfg(target_os = "linux")]
use elementium_platform::SecretStore;
#[cfg(target_os = "linux")]
use photon_api::events::Event;
#[cfg(target_os = "linux")]
use photon_core::obs::keys::{SecretStreamKeys, StreamKeyStore};
#[cfg(target_os = "linux")]
pub use photon_core::obs::{DEFAULT_PORT, ObsWhipConfig, ObsWhipShared, StreamKey};
#[cfg(target_os = "linux")]
use photon_core::settings::sections::obs::ObsPage;

#[cfg(target_os = "linux")]
use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
#[cfg(target_os = "linux")]
use crate::runtime::AsyncBridge;
#[cfg(target_os = "linux")]
use crate::ui::text_select::CopyTextRequested;

/// The client's handle on the secret store, and the OBS page's.
#[cfg(target_os = "linux")]
pub type SharedSecrets = (Option<Box<dyn SecretStore>>, Option<Arc<dyn SecretStore>>);

/// Split the platform's secret store so the client and the OBS page share it: the client
/// keeps its session in it, the page the stream key.
#[cfg(target_os = "linux")]
#[must_use]
pub fn share_secrets(secrets: Option<Box<dyn SecretStore>>) -> SharedSecrets {
    let shared: Option<Arc<dyn SecretStore>> = secrets.map(Arc::from);
    let client = shared
        .clone()
        .map(|store| -> Box<dyn SecretStore> { Box::new(store) });
    (client, shared)
}

/// Start the core's OBS `page` over `secrets`, and return the provider calls open when the
/// user shares from OBS. Both read the page's [`ObsWhipShared`].
#[cfg(target_os = "linux")]
pub fn install(
    app: &mut App,
    secrets: Option<Arc<dyn SecretStore>>,
    page: Arc<ObsPage>,
) -> Arc<dyn elementium_platform::encoded_share::EncodedShareProvider> {
    let shared = page.shared().clone();
    app.add_plugins(ObsPlugin {
        page,
        keys: secrets
            .map(|store| -> Arc<dyn StreamKeyStore> { Arc::new(SecretStreamKeys::new(store)) }),
    });
    Arc::new(provider::WhipShareProvider::new(shared))
}

/// Hands the core's OBS page the secret store and the runtime it reads the stream key on,
/// and puts what the page copies on the clipboard.
#[cfg(target_os = "linux")]
struct ObsPlugin {
    page: Arc<ObsPage>,
    keys: Option<Arc<dyn StreamKeyStore>>,
}

/// The page and where its key is kept, until Startup hands them over.
#[cfg(target_os = "linux")]
#[derive(Resource)]
struct ObsStart {
    page: Arc<ObsPage>,
    keys: Option<Arc<dyn StreamKeyStore>>,
}

#[cfg(target_os = "linux")]
impl Plugin for ObsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.insert_resource(ObsStart {
            page: Arc::clone(&self.page),
            keys: self.keys.clone(),
        })
        .add_message::<CopyTextRequested>()
        .add_systems(Startup, start_page)
        .add_systems(Update, copy.after(CoreEventsSet));
    }
}

/// Read the kept key, or make one, on the async runtime. With no runtime the key has
/// nowhere to be read from, which the page shows as having no store.
#[cfg(target_os = "linux")]
fn start_page(
    mut commands: Commands,
    start: Option<Res<ObsStart>>,
    bridge: Option<Res<AsyncBridge>>,
) {
    let Some(start) = start else {
        return;
    };
    if bridge.is_none() {
        tracing::warn!("obs: no async runtime to read the stream key on");
    }
    let spawner = bridge.map(|bridge| bridge.spawner());
    start.page.start(start.keys.clone().zip(spawner));
    commands.remove_resource::<ObsStart>();
}

#[cfg(target_os = "linux")]
fn copy(mut events: MessageReader<CoreEvent>, mut copies: MessageWriter<CopyTextRequested>) {
    for CoreEvent(event) in events.read() {
        if let Event::Copy(text) = event {
            copies.write(CopyTextRequested(text.expose().to_owned()));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use bevy::prelude::*;
    use photon_api::events::{CopyText, Event};

    use super::copy;
    use crate::core_events::CoreEvent;
    use crate::ui::text_select::CopyTextRequested;

    #[test]
    fn what_the_core_copies_goes_to_the_clipboard() {
        let mut app = App::new();
        app.add_message::<CoreEvent>()
            .add_message::<CopyTextRequested>()
            .add_systems(Update, copy);
        app.world_mut()
            .write_message(CoreEvent(Event::SaveDiagnostics));
        app.world_mut()
            .write_message(CoreEvent(Event::Copy(CopyText::new("the text".to_owned()))));
        app.update();
        let copies: Vec<String> = app
            .world_mut()
            .resource_mut::<Messages<CopyTextRequested>>()
            .drain()
            .map(|copy| copy.0)
            .collect();
        assert_eq!(copies, ["the text"]);
    }
}
