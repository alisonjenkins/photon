//! The calls page's choices, applied here.
//!
//! The core builds the page and keeps what the user chose. This reads the choices from
//! [`SettingsApi::call_prefs`]: the speaking look the call tiles draw and the GPU JPEG switch
//! it hands to the codec. When the page's device button is pressed the core asks for the
//! device picker, and this opens it.

use bevy::prelude::*;
use photon_api::calls::CallPrefs;
pub use photon_api::calls::SpeakingLook;
use photon_api::events::{Event, Surface};
use photon_api::settings::SettingsApi;

use crate::client_bridge::ClientHandle;
use crate::core_events::{CoreEvent, CoreEventsPlugin, CoreEventsSet};
use crate::ui::device_picker::OpenDevicePickerRequested;

/// The speaking look the call tiles draw, as last read from the core.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CallLook {
    pub speaking: SpeakingLook,
}

/// Applies the calls page's choices and opens the device picker when the core asks.
#[derive(Debug, Default, Clone, Copy)]
pub struct CallsPagePlugin;

impl Plugin for CallsPagePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CoreEventsPlugin>() {
            app.add_plugins(CoreEventsPlugin);
        }
        app.init_resource::<CallLook>()
            .init_resource::<GpuJpegSwitch>()
            .add_message::<OpenDevicePickerRequested>()
            // After Update, so a choice made this frame reaches the tiles this frame.
            .add_systems(PostUpdate, follow_prefs)
            .add_systems(Update, open.after(CoreEventsSet));
    }
}

/// Where the GPU JPEG choice goes: the codec's process-wide switch.
///
/// A resource rather than a direct call so a test can watch its own app's choice; every app in
/// a test binary shares the codec's switch, and another test's app starting up would overwrite
/// it.
#[derive(Resource, Clone)]
pub struct GpuJpegSwitch(pub std::sync::Arc<dyn Fn(bool) + Send + Sync>);

impl Default for GpuJpegSwitch {
    fn default() -> Self {
        #[cfg(target_os = "linux")]
        return Self(std::sync::Arc::new(
            elementium_codec::hardware::set_gpu_jpeg_decode_allowed,
        ));
        #[cfg(not(target_os = "linux"))]
        Self(std::sync::Arc::new(|_| {}))
    }
}

/// The prefs as last applied, and the version they were read at.
#[derive(Debug, Default)]
struct Applied {
    version: Option<u64>,
    prefs: Option<CallPrefs>,
}

/// Follows the core's call prefs: the look for the tiles, and the GPU switch for the codec,
/// told at start-up and whenever it changes. The switch takes effect on the next camera frame,
/// in a running call too.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn follow_prefs(
    client: Option<Res<ClientHandle>>,
    switch: Res<GpuJpegSwitch>,
    mut look: ResMut<CallLook>,
    mut applied: Local<Applied>,
) {
    let Some(client) = client else {
        return;
    };
    let observable = client.core().call_prefs();
    let version = observable.version();
    if applied.version == Some(version) {
        return;
    }
    applied.version = Some(version);
    let prefs = *observable.snapshot();
    look.set_if_neq(CallLook {
        speaking: prefs.speaking,
    });
    if applied.prefs.map(|before| before.gpu_jpeg_decode) != Some(prefs.gpu_jpeg_decode) {
        tracing::debug!(on = prefs.gpu_jpeg_decode, "gpu jpeg decode switched");
        (switch.0)(prefs.gpu_jpeg_decode);
    }
    applied.prefs = Some(prefs);
}

fn open(
    mut events: MessageReader<CoreEvent>,
    mut picker: MessageWriter<OpenDevicePickerRequested>,
) {
    for CoreEvent(event) in events.read() {
        if *event == Event::Open(Surface::DevicePicker) {
            picker.write(OpenDevicePickerRequested);
        }
    }
}

#[cfg(all(test, feature = "fake"))]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use bevy::ecs::message::Messages;
    use elementium_client::fake::FakeClient;
    use photon_api::settings::Edit;
    use photon_core::FakePort;

    use super::*;
    use crate::settings::{SettingEdited, SettingsPlugin};

    fn app_with(codec: &Arc<AtomicBool>) -> App {
        let mut app = App::new();
        app.insert_resource(GpuJpegSwitch(Arc::new({
            let codec = Arc::clone(codec);
            move |allowed| codec.store(allowed, Ordering::Relaxed)
        })))
        .add_plugins((SettingsPlugin, CallsPagePlugin))
        .insert_resource(ClientHandle::new(Arc::new(
            FakePort::new(FakeClient::new()),
        )));
        app.update();
        app
    }

    fn edit(app: &mut App, row: &'static str, edit: Edit) {
        app.world_mut().write_message(SettingEdited {
            page: "calls",
            row,
            edit,
        });
        app.update();
        app.update();
    }

    #[test]
    fn a_chosen_look_reaches_the_tiles() {
        let codec = Arc::new(AtomicBool::new(true));
        let mut app = app_with(&codec);
        assert_eq!(
            app.world().resource::<CallLook>().speaking,
            SpeakingLook::Glow
        );

        edit(&mut app, "speaking", Edit::Choose(1));

        assert_eq!(
            app.world().resource::<CallLook>().speaking,
            SpeakingLook::Edge
        );
    }

    /// Flipping the switch reaches the codec, which every camera frame consults.
    #[cfg(target_os = "linux")]
    #[test]
    fn turning_the_switch_off_stops_the_codec_taking_jpegs() {
        let codec = Arc::new(AtomicBool::new(false));
        let mut app = app_with(&codec);
        assert!(
            codec.load(Ordering::Relaxed),
            "the switch was not told the choice at start-up"
        );

        edit(&mut app, "gpu_jpeg", Edit::Toggle(false));
        assert!(
            !codec.load(Ordering::Relaxed),
            "turning the switch off did not reach the codec"
        );

        edit(&mut app, "gpu_jpeg", Edit::Toggle(true));
        assert!(
            codec.load(Ordering::Relaxed),
            "turning the switch back on did not reach the codec"
        );
    }

    #[test]
    fn the_device_button_opens_the_picker_while_a_call_is_held() {
        let codec = Arc::new(AtomicBool::new(true));
        let mut app = app_with(&codec);
        let core = Arc::clone(app.world().resource::<ClientHandle>().core());
        core.calls()
            .publish_detail(photon_core::call::status::CallDetail {
                call: photon_core::call::status::CallStatus {
                    room_id: Some("!room:example.org".to_owned()),
                    state: photon_core::call::state::CallState::Connected,
                    participants: 0,
                },
                ..Default::default()
            });

        edit(&mut app, "devices", Edit::Action("devices"));

        let messages = app
            .world()
            .resource::<Messages<OpenDevicePickerRequested>>();
        assert_eq!(messages.get_cursor().read(messages).count(), 1);
    }
}
