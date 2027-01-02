//! The calls settings page, built by the core with no Bevy: the speaking look and the GPU
//! switch it keeps, published to the GUI as call preferences, and the device picker button
//! it offers while a call is held.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;
use std::sync::Arc;

use photon_api::calls::{CallPrefs, SpeakingLook};
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi, Surface};
use photon_api::settings::{Control, Edit, Row, SettingsApi, SettingsEditError};
use photon_core::call::state::CallState;
use photon_core::call::status::{CallDetail, CallStatus};
use photon_core::call::video_quality::VideoQuality;
use photon_core::settings::{FsStorage, SettingsService};
use photon_core::{Core, FakeCore, FakePort};
use photon_platform::call_media::TrackKind;
use photon_platform::codec::VideoCodec;
use support::{fake_client, fake_core};

fn rows(core: &FakeCore) -> Vec<Row> {
    core.settings()
        .snapshot()
        .pages
        .iter()
        .find(|page| page.info.id == "calls")
        .map(|page| page.rows.clone())
        .expect("the core shows a calls page")
}

fn row(core: &FakeCore, id: &str) -> Row {
    rows(core)
        .into_iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("the calls page has a {id} row"))
}

fn selected_look(core: &FakeCore) -> Option<usize> {
    match row(core, "speaking").control {
        Control::Choice { selected, .. } => Some(selected),
        _ => None,
    }
}

fn core_in(dir: &Path) -> FakeCore {
    let settings = SettingsService::new(
        Arc::new(FsStorage),
        Some(dir.to_path_buf()),
        photon_core::request_ui_wake,
    );
    Core::new(FakePort::new(fake_client()))
        .0
        .with_settings(settings)
}

/// The call in `room`, connected.
fn held_in(room: &str) -> CallDetail {
    CallDetail {
        call: CallStatus {
            room_id: Some(room.to_owned()),
            state: CallState::Connected,
            participants: 0,
        },
        ..CallDetail::default()
    }
}

#[test]
fn a_new_core_offers_the_looks_with_glow_chosen_and_the_gpu_on() {
    let core = fake_core(&fake_client());
    assert_eq!(
        row(&core, "speaking").control,
        Control::Choice {
            options: vec!["Glow".to_owned(), "Edge".to_owned(), "Dot only".to_owned()],
            selected: 0,
        }
    );
    assert_eq!(*core.call_prefs().snapshot(), CallPrefs::default());
    assert!(core.call_prefs().snapshot().gpu_jpeg_decode);
    let gpu = rows(&core).into_iter().find(|row| row.id == "gpu_jpeg");
    if cfg!(target_os = "linux") {
        assert_eq!(gpu.map(|row| row.control), Some(Control::Toggle(true)));
    } else {
        assert_eq!(gpu, None, "only Linux has a GPU path to switch");
    }
}

#[test]
fn choices_reach_the_call_prefs_and_are_there_at_the_next_start() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let core = core_in(dir.path());
    let before = core.call_prefs().version();

    core.edit_setting("calls", "speaking", Edit::Choose(1))
        .expect("the look is the core's");
    core.edit_setting("calls", "gpu_jpeg", Edit::Toggle(false))
        .expect("the GPU switch is the core's");

    core.edit_setting("calls", "show-own-camera", Edit::Toggle(false))
        .expect("which tiles show is the core's");
    core.edit_setting("calls", "show-without-video", Edit::Toggle(false))
        .expect("which tiles show is the core's");

    let chosen = CallPrefs {
        speaking: SpeakingLook::Edge,
        gpu_jpeg_decode: false,
        show_own_camera: false,
        show_without_video: false,
    };
    assert_eq!(*core.call_prefs().snapshot(), chosen);
    assert!(core.call_prefs().version() > before);
    assert_eq!(selected_look(&core), Some(1));

    let next_start = core_in(dir.path());
    assert_eq!(*next_start.call_prefs().snapshot(), chosen);
    assert_eq!(selected_look(&next_start), Some(1));
}

#[test]
fn files_written_before_the_page_moved_load_unchanged() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    std::fs::write(
        dir.path().join("settings-call_look.json"),
        r#"{ "speaking": "off" }"#,
    )
    .expect("an old look file");
    // Written before the GPU switch existed: it stays on.
    std::fs::write(dir.path().join("settings-video_prefs.json"), "{}").expect("an old video file");

    let core = core_in(dir.path());

    assert_eq!(
        *core.call_prefs().snapshot(),
        CallPrefs {
            speaking: SpeakingLook::Off,
            ..CallPrefs::default()
        }
    );
}

#[test]
fn the_camera_and_share_quality_are_picked_apart_followed_by_calls_and_kept() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let core = core_in(dir.path());
    let quality = core.calls().video_quality();
    assert_eq!(
        quality.limits(TrackKind::Screen),
        VideoQuality::Standard.screen(),
        "sent as before until something is picked"
    );
    core.edit_setting("calls", "camera-quality", Edit::Choose(0))
        .expect("the quality is the core's");
    core.edit_setting("calls", "share-quality", Edit::Choose(2))
        .expect("the quality is the core's");
    let picked = |core: &FakeCore| {
        let quality = core.calls().video_quality();
        (
            quality.limits(TrackKind::Camera),
            quality.limits(TrackKind::Screen),
        )
    };
    let wanted = (VideoQuality::SaveData.camera(), VideoQuality::Sharper.screen());
    assert_eq!(quality.limits(TrackKind::Camera), wanted.0, "a running call follows");
    assert_eq!(picked(&core), wanted);
    drop(core);
    let core = core_in(dir.path());
    assert_eq!(picked(&core), wanted, "kept for the next start");
    core.edit_setting("calls", "share-quality", Edit::Choose(3))
        .expect("the quality is the core's");
    assert_eq!(picked(&core).1, VideoQuality::Text.screen());
    core.edit_setting("calls", "share-quality", Edit::Choose(4))
        .expect("the quality is the core's");
    assert_eq!(picked(&core).1, VideoQuality::Smooth.screen());
    let unlisted = core.edit_setting("calls", "camera-quality", Edit::Choose(3));
    assert!(unlisted.is_err(), "a camera has no choice for text");
}

#[test]
fn the_video_format_picked_is_asked_for_and_kept() {
    let dir = tempfile::tempdir().expect("a directory");
    let core = core_in(dir.path());
    let codec = |core: &FakeCore| {
        let quality = core.calls().video_quality();
        quality.publish_spec(TrackKind::Camera).codec
    };
    assert_eq!(codec(&core), None, "the call chooses");
    core.edit_setting("calls", "video-format", Edit::Choose(1))
        .expect("the format is the core's");
    assert_eq!(codec(&core), Some(VideoCodec::Vp8));
    assert!(core.edit_setting("calls", "video-format", Edit::Choose(3)).is_err());
    drop(core);
    assert_eq!(codec(&core_in(dir.path())), Some(VideoCodec::Vp8));
}

#[test]
fn an_unchanged_choice_does_not_republish_the_prefs() {
    let core = fake_core(&fake_client());
    let before = core.call_prefs().version();
    core.edit_setting("calls", "speaking", Edit::Choose(0))
        .expect("the look is the core's");
    assert_eq!(core.call_prefs().version(), before);
}

#[test]
fn low_bandwidth_is_followed_by_calls_and_kept() {
    let core = fake_core(&fake_client());
    let quality = core.calls().video_quality();
    assert!(!quality.low_bandwidth(), "off until asked for");
    core.edit_setting("calls", "low-bandwidth", Edit::Toggle(true))
        .expect("the switch is the core's");
    assert!(quality.low_bandwidth(), "a running call follows");
    assert!(core.calls().video_quality().low_bandwidth());
}

#[test]
fn sound_first_on_a_weak_connection_is_on_and_apart_from_low_bandwidth() {
    let core = fake_core(&fake_client());
    let on = |id: &str| matches!(row(&core, id).control, Control::Toggle(true));
    assert!(on("adapt-cameras"), "on until turned off");
    core.edit_setting("calls", "low-bandwidth", Edit::Toggle(true))
        .expect("the switch is the core's");
    core.edit_setting("calls", "adapt-cameras", Edit::Toggle(false))
        .expect("the switch is the core's");
    assert!(on("low-bandwidth") && !on("adapt-cameras"));
    assert!(!core.calls().video_quality().adapts_cameras(), "a running call follows");
}

#[test]
fn the_device_button_shows_only_while_a_call_is_held_and_asks_for_the_picker() {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    assert!(row(&core, "devices").actions.is_empty());
    assert!(matches!(
        core.edit_setting("calls", "devices", Edit::Action("devices")),
        Err(SettingsEditError::UnknownRow { .. })
    ));

    core.calls().publish_detail(held_in("!room:example.org"));
    assert_eq!(
        row(&core, "devices")
            .actions
            .first()
            .map(|action| action.id),
        Some("devices")
    );
    core.edit_setting("calls", "devices", Edit::Action("devices"))
        .expect("the device button is the core's while a call is held");
    assert_eq!(recorder.events(), vec![Event::Open(Surface::DevicePicker)]);

    core.calls().publish_detail(CallDetail::default());
    assert!(row(&core, "devices").actions.is_empty());
}

#[test]
fn an_edit_the_page_does_not_take_is_refused_with_its_row() {
    let core = fake_core(&fake_client());
    assert_eq!(
        core.edit_setting("calls", "speaking", Edit::Choose(3)),
        Err(SettingsEditError::UnknownRow {
            page: "calls".to_owned(),
            row: "speaking".to_owned(),
        })
    );
    assert!(matches!(
        core.edit_setting("calls", "nope", Edit::Toggle(true)),
        Err(SettingsEditError::UnknownRow { .. })
    ));
}

/// It keeps the microphone open while muted, so nobody gets it without asking.
#[test]
fn the_warning_about_talking_while_muted_is_off_until_asked_for_and_then_kept() {
    let dir = tempfile::tempdir().expect("a directory");
    let core = core_in(dir.path());
    let is_on = |core: &FakeCore| row(core, "talking-muted").control;
    assert_eq!(is_on(&core), Control::Toggle(false));
    core.edit_setting("calls", "talking-muted", Edit::Toggle(true))
        .expect("the page takes it");
    assert_eq!(is_on(&core), Control::Toggle(true));
    assert_eq!(is_on(&core_in(dir.path())), Control::Toggle(true), "the next start");
}
