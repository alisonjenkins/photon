//! Sharing what OBS makes (spec 012): OBS streams over WHIP to an endpoint on this machine,
//! and the call carries its H.264 and Opus as the screen share and its audio, unchanged.
//!
//! The page and the provider are wired in [`photon_native::obs`], the same for every GUI.
//! Here the page is started once the async runtime is up, and what it copies goes to the
//! clipboard. Native only, Linux for now: a browser page cannot listen on a port.

#[cfg(target_os = "linux")]
use std::sync::Arc;

#[cfg(target_os = "linux")]
use bevy::prelude::*;
#[cfg(target_os = "linux")]
use photon_api::events::Event;
#[cfg(target_os = "linux")]
use photon_native::obs::Obs;

#[cfg(target_os = "linux")]
use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
#[cfg(target_os = "linux")]
use crate::runtime::AsyncBridge;
#[cfg(target_os = "linux")]
use crate::ui::text_select::CopyTextRequested;

/// Start `obs`'s page at Startup and return the provider calls open when the user shares from
/// OBS.
#[cfg(target_os = "linux")]
pub fn install(
    app: &mut App,
    obs: Obs,
) -> Arc<dyn elementium_platform::encoded_share::EncodedShareProvider> {
    let provider = obs.provider();
    app.add_plugins(ObsPlugin { obs });
    provider
}

/// Starts the OBS page on the async runtime, and puts what the page copies on the clipboard.
#[cfg(target_os = "linux")]
struct ObsPlugin {
    obs: Obs,
}

/// The page and where its key is kept, until Startup hands them over.
#[cfg(target_os = "linux")]
#[derive(Resource)]
struct ObsStart(Obs);

#[cfg(target_os = "linux")]
impl Plugin for ObsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.insert_resource(ObsStart(self.obs.clone()))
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
    start.0.start(bridge.map(|bridge| bridge.spawner()));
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
