//! The calls page: how a tile shows who is speaking, and the way to the device picker.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::frontend::{BevyFrontend, ShownCall};
use crate::settings::{
    AppSettingsExt, Edit, PageInfo, Row, Setting, SettingEdited, SettingsPages, publish_rows,
};
use crate::ui::call_bar::held_call_room;
use crate::ui::device_picker::OpenDevicePickerRequested;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "calls",
    title: "Calls",
    order: 30,
};

/// How a call tile shows that its person is speaking.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeakingLook {
    /// The edge lights in the accent with a soft glow outside it.
    #[default]
    Glow,
    /// The edge lights, with no glow.
    Edge,
    /// Only the dot in the name pill lights.
    Off,
}

impl SpeakingLook {
    /// Every look, in the order the page offers them.
    pub const ALL: [Self; 3] = [Self::Glow, Self::Edge, Self::Off];

    /// The look's name on the page.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Glow => "Glow",
            Self::Edge => "Edge",
            Self::Off => "Dot only",
        }
    }

    /// Whether the tile's edge lights.
    #[must_use]
    pub const fn lights_edge(self) -> bool {
        matches!(self, Self::Glow | Self::Edge)
    }

    /// Whether the glow outside the edge shows.
    #[must_use]
    pub const fn glows(self) -> bool {
        matches!(self, Self::Glow)
    }
}

/// What the calls page keeps.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallLook {
    pub speaking: SpeakingLook,
}

impl Setting for CallLook {
    const KEY: &'static str = "call_look";
}

/// What the calls page keeps about how video is processed.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoPrefs {
    /// Decode the camera's JPEG pictures on the GPU, where it can. On by default.
    pub gpu_jpeg_decode: bool,
}

impl Default for VideoPrefs {
    fn default() -> Self {
        Self {
            gpu_jpeg_decode: true,
        }
    }
}

impl Setting for VideoPrefs {
    const KEY: &'static str = "video_prefs";
}

/// The switch for GPU JPEG decoding. Offered only where there is a GPU path to switch.
#[must_use]
pub fn gpu_jpeg_row(prefs: VideoPrefs) -> Row {
    Row::toggle(
        "gpu_jpeg",
        "Decode camera video on the GPU",
        prefs.gpu_jpeg_decode,
    )
    .hint(
        "Most webcams send JPEG. The GPU can decode, scale and encode it with almost no CPU. \
         Turn this off if your graphics driver misbehaves with the camera on; the CPU does \
         the work instead. The PHOTON_GPU_JPEG=0 environment variable also turns it off.",
    )
}

/// Every row of the page: the speaking look, the device picker, and where it applies the
/// GPU switch.
#[must_use]
pub fn page_rows(look: CallLook, in_call: bool, video: VideoPrefs) -> Vec<Row> {
    let mut all = rows(look, in_call);
    if cfg!(target_os = "linux") {
        all.push(gpu_jpeg_row(video));
    }
    all
}

/// The rows for `look`, offering the device picker while a call is held.
#[must_use]
pub fn rows(look: CallLook, in_call: bool) -> Vec<Row> {
    let selected = SpeakingLook::ALL
        .iter()
        .position(|candidate| *candidate == look.speaking)
        .unwrap_or_default();
    let devices = Row::note("devices", "Microphone and camera");
    let devices = if in_call {
        devices
            .hint("Switch what this call uses. Ctrl+Shift+G.")
            .action("devices", "Choose…")
    } else {
        devices.hint("Join a call to switch devices. Ctrl+Shift+G in a call.")
    };
    vec![
        Row::choice(
            "speaking",
            "Speaking indicator",
            SpeakingLook::ALL.map(SpeakingLook::label),
            selected,
        )
        .hint("How a call tile shows that its person is talking."),
        devices,
    ]
}

/// The calls page.
#[derive(Debug, Default, Clone, Copy)]
pub struct CallsPagePlugin;

impl Plugin for CallsPagePlugin {
    fn build(&self, app: &mut App) {
        app.register_setting::<CallLook>()
            .register_setting::<VideoPrefs>()
            .add_settings_page(PAGE)
            .init_resource::<BevyFrontend>()
            .init_resource::<GpuJpegSwitch>()
            .add_message::<OpenDevicePickerRequested>()
            .add_systems(Update, (act, apply_video_prefs, publish).chain());
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn publish(
    look: Res<CallLook>,
    video: Res<VideoPrefs>,
    mut call: ShownCall,
    mut pages: ResMut<SettingsPages>,
) {
    if !(look.is_changed() || video.is_changed() || call.changed() || pages.is_added()) {
        return;
    }
    publish_rows(
        &mut pages,
        PAGE.id,
        page_rows(*look, held_call_room(call.vm()).is_some(), *video),
    );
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

/// Tell the codec what the user chose, at start-up and whenever it changes. Takes effect on
/// the next camera frame, in a running call too.
#[allow(clippy::needless_pass_by_value)]
fn apply_video_prefs(video: Res<VideoPrefs>, switch: Res<GpuJpegSwitch>) {
    if video.is_changed() {
        (switch.0)(video.gpu_jpeg_decode);
    }
}

fn act(
    mut edits: MessageReader<SettingEdited>,
    mut look: ResMut<CallLook>,
    mut video: ResMut<VideoPrefs>,
    mut picker: MessageWriter<OpenDevicePickerRequested>,
) {
    for edit in edits.read().filter(|edit| edit.page == PAGE.id) {
        match (edit.row, &edit.edit) {
            ("gpu_jpeg", Edit::Toggle(on)) => {
                video.set_if_neq(VideoPrefs {
                    gpu_jpeg_decode: *on,
                });
            }
            ("speaking", Edit::Choose(index)) => {
                if let Some(speaking) = SpeakingLook::ALL.get(*index).copied() {
                    look.set_if_neq(CallLook { speaking });
                }
            }
            ("devices", Edit::Action("devices")) => {
                picker.write(OpenDevicePickerRequested);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, reason = "tests index lists they just built")]
mod tests {
    use super::*;
    use crate::settings::Control;

    #[test]
    fn the_look_reads_from_its_saved_name() {
        let read = crate::settings::store::parse::<CallLook>(br#"{"speaking": "edge"}"#);
        assert_eq!(
            read.ok().map(|look| look.speaking),
            Some(SpeakingLook::Edge)
        );
        assert!(SpeakingLook::Glow.glows() && SpeakingLook::Glow.lights_edge());
        assert!(!SpeakingLook::Edge.glows() && SpeakingLook::Edge.lights_edge());
        assert!(!SpeakingLook::Off.lights_edge());
    }

    #[test]
    fn the_page_lights_the_chosen_look_and_offers_devices_only_in_a_call() {
        let rows_out = rows(
            CallLook {
                speaking: SpeakingLook::Off,
            },
            false,
        );
        assert_eq!(
            rows_out[0].control,
            Control::Choice {
                options: vec!["Glow".to_owned(), "Edge".to_owned(), "Dot only".to_owned()],
                selected: 2
            }
        );
        assert!(rows_out[1].actions.is_empty());
        assert_eq!(rows(CallLook::default(), true)[1].actions[0].id, "devices");
    }

    #[test]
    fn choosing_a_look_keeps_it() {
        let mut app = App::new();
        app.add_plugins((crate::settings::SettingsPlugin, CallsPagePlugin));
        app.update();
        app.world_mut().write_message(SettingEdited {
            page: PAGE.id,
            row: "speaking",
            edit: Edit::Choose(1),
        });
        app.update();
        assert_eq!(
            app.world().resource::<CallLook>().speaking,
            SpeakingLook::Edge
        );
        let page = app
            .world()
            .resource::<SettingsPages>()
            .page(PAGE.id)
            .cloned();
        assert!(matches!(
            page.map(|page| page.rows[0].control.clone()),
            Some(Control::Choice { selected: 1, .. })
        ));
    }

    /// GPU JPEG decoding is on until the user turns it off, and a settings file written before
    /// the switch existed keeps it on.
    #[test]
    fn gpu_jpeg_decode_is_on_by_default_and_for_older_files() {
        assert!(VideoPrefs::default().gpu_jpeg_decode);
        let read = crate::settings::store::parse::<VideoPrefs>(b"{}");
        assert_eq!(read.ok().map(|p| p.gpu_jpeg_decode), Some(true));
        let off = crate::settings::store::parse::<VideoPrefs>(br#"{"gpu_jpeg_decode": false}"#);
        assert_eq!(off.ok().map(|p| p.gpu_jpeg_decode), Some(false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_page_offers_the_gpu_switch_in_the_state_it_is_in() {
        let on = page_rows(CallLook::default(), false, VideoPrefs::default());
        assert_eq!(on.last().map(|r| r.id), Some("gpu_jpeg"));
        assert_eq!(
            on.last().map(|r| r.control.clone()),
            Some(Control::Toggle(true))
        );
        let off = page_rows(
            CallLook::default(),
            false,
            VideoPrefs {
                gpu_jpeg_decode: false,
            },
        );
        assert_eq!(
            off.last().map(|r| r.control.clone()),
            Some(Control::Toggle(false))
        );
    }

    /// Flipping the switch reaches the codec, which every camera frame consults. One test,
    /// because the codec's flag is process-wide.
    #[cfg(target_os = "linux")]
    #[test]
    fn turning_the_switch_off_stops_the_codec_taking_jpegs() {
        let codec = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let mut app = App::new();
        app.insert_resource(GpuJpegSwitch(std::sync::Arc::new({
            let codec = std::sync::Arc::clone(&codec);
            move |allowed| codec.store(allowed, std::sync::atomic::Ordering::Relaxed)
        })));
        app.add_plugins((crate::settings::SettingsPlugin, CallsPagePlugin));
        app.update();
        app.world_mut().write_message(SettingEdited {
            page: PAGE.id,
            row: "gpu_jpeg",
            edit: Edit::Toggle(false),
        });
        app.update();
        assert!(!app.world().resource::<VideoPrefs>().gpu_jpeg_decode);
        assert!(
            !codec.load(std::sync::atomic::Ordering::Relaxed),
            "turning the switch off did not reach the codec"
        );

        app.world_mut().write_message(SettingEdited {
            page: PAGE.id,
            row: "gpu_jpeg",
            edit: Edit::Toggle(true),
        });
        app.update();
        assert!(app.world().resource::<VideoPrefs>().gpu_jpeg_decode);
        assert!(
            codec.load(std::sync::atomic::Ordering::Relaxed),
            "turning the switch back on did not reach the codec"
        );
    }
}
