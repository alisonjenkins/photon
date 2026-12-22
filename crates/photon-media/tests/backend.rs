//! Linux device backends, through their pure mappings only.
//!
//! Nothing here opens a camera, a microphone or a `PipeWire` connection: each test feeds the
//! mapping a result it built by hand and checks what the platform type it becomes.

// Test assertions fail by panicking, and the fixtures index known-length lists.
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use std::error::Error as _;

use photon_media::camera::PipewireCameraBackend;
use photon_media::camera::{
    camera_candidates, camera_devices_from_sources, camera_error_from_pipewire,
    resolve_camera_node,
};
use photon_media::device_enumeration::{CpalAudioDevices, Described, audio_devices};
use photon_media::device_holders::DeviceHolder;
use photon_media::pipewire_nodes::{PipewireError, PipewireVideoSource};
use photon_platform::{AudioDevices, CameraBackend, CameraError};
use photon_types::{MediaDevice, MediaDeviceKind};

fn camera(node_id: u32, description: &str) -> PipewireVideoSource {
    PipewireVideoSource {
        node_id,
        name: format!("v4l2_input.test-{node_id}"),
        description: description.to_owned(),
        device_path: Some(format!("/dev/video{node_id}")),
    }
}

fn holder() -> DeviceHolder {
    DeviceHolder {
        device: "/dev/video2".to_owned(),
        pid: 4242,
        process: "electron".to_owned(),
        app: Some("signal".to_owned()),
    }
}

/// `(id, label, kind)` of a device. `MediaDevice` has no `PartialEq`, so compare its fields.
const fn fields(device: &MediaDevice) -> (&str, &str, MediaDeviceKind) {
    (device.id.as_str(), device.label.as_str(), device.kind)
}

#[test]
fn a_microphone_is_listed_under_its_label_with_the_hosts_name_in_its_id() {
    let devices = audio_devices(
        MediaDeviceKind::AudioInput,
        &[Described {
            id: Some("alsa:hw:CARD=2,DEV=0".to_owned()),
            label: Some("USB Mic".to_owned()),
        }],
    );
    assert_eq!(devices.len(), 1);
    assert_eq!(
        fields(&devices[0]),
        (
            "audio-input|alsa:hw:CARD=2,DEV=0|USB Mic",
            "USB Mic",
            MediaDeviceKind::AudioInput
        )
    );
}

#[test]
fn an_unnamed_speaker_is_listed_under_a_label_built_from_its_position() {
    let devices = audio_devices(MediaDeviceKind::AudioOutput, &[Described::default()]);
    assert_eq!(devices.len(), 1);
    assert_eq!(
        fields(&devices[0]),
        (
            "audio-output-0|Speaker 0",
            "Speaker 0",
            MediaDeviceKind::AudioOutput
        )
    );
}

#[test]
fn no_audio_devices_is_an_empty_list() {
    assert!(audio_devices(MediaDeviceKind::AudioInput, &[]).is_empty());
}

#[test]
fn the_pipewire_camera_backend_reports_cameras_available() {
    // Reporting is a constant: PipeWire is only asked when listing or starting.
    assert!(PipewireCameraBackend.capabilities().available);
}

#[test]
fn the_cpal_audio_backend_offers_input_and_output_but_not_output_choice() {
    // The output player has no device parameter, so `select_output` must stay false.
    let caps = CpalAudioDevices.capabilities();
    assert!(caps.input);
    assert!(caps.output);
    assert!(!caps.select_output);
}

#[test]
fn pipewire_camera_maps_to_a_video_input_with_its_name_in_the_id() {
    let devices = camera_devices_from_sources(&[camera(247, "OBSBOT Tiny 2 Lite (V4L2)")]);
    assert_eq!(devices.len(), 1);
    assert_eq!(
        fields(&devices[0]),
        (
            "video-input-pw-name-v4l2_input.test-247",
            "OBSBOT Tiny 2 Lite (V4L2)",
            MediaDeviceKind::VideoInput
        )
    );
}

#[test]
fn every_listed_camera_id_resolves_to_its_node() {
    let unnamed = PipewireVideoSource {
        name: String::new(),
        ..camera(5, "No name")
    };
    let twin = PipewireVideoSource {
        name: camera(247, "").name,
        ..camera(9, "Same name as A")
    };
    let sources = [camera(247, "A"), camera(301, "B"), unnamed, twin];
    let nodes: Vec<_> = camera_devices_from_sources(&sources)
        .iter()
        .map(|device| resolve_camera_node(&sources, Some(&device.id)).ok())
        .collect();
    assert_eq!(nodes, [Some(247), Some(301), Some(5), Some(9)]);
}

/// `PipeWire` hands out node numbers afresh, and may give a picked camera's to another.
#[test]
fn a_camera_id_names_the_same_camera_once_pipewire_has_renumbered_them() {
    let obs = camera(80, "OBS");
    let mjpeg = camera(81, "MJPEG");
    let picked = camera_devices_from_sources(&[obs.clone(), mjpeg.clone()])[1]
        .id
        .clone();
    let after = [
        PipewireVideoSource { node_id: 81, ..obs },
        PipewireVideoSource {
            node_id: 95,
            ..mjpeg
        },
    ];
    assert_eq!(resolve_camera_node(&after, Some(&picked)).ok(), Some(95));
}

#[test]
fn an_unlisted_camera_id_is_not_found_and_names_the_id() {
    let sources = [camera(247, "A")];
    match resolve_camera_node(&sources, Some("video-input-pw-9")) {
        Err(CameraError::NotFound { device_id }) => assert_eq!(device_id, "video-input-pw-9"),
        other => panic!("expected NotFound for an unlisted node, got {other:?}"),
    }
}

#[test]
fn a_v4l2_only_camera_id_does_not_resolve_to_a_pipewire_node() {
    let sources = [camera(247, "A")];
    assert!(matches!(
        resolve_camera_node(&sources, Some("video-input-3")),
        Err(CameraError::NotFound { .. })
    ));
}

#[test]
fn no_camera_id_resolves_to_the_first_listed_camera() {
    let sources = [camera(247, "A"), camera(301, "B")];
    assert_eq!(resolve_camera_node(&sources, None).ok(), Some(247));
}

#[test]
fn the_chosen_camera_is_tried_first_then_every_other_once() {
    let sources = [camera(122, "A"), camera(124, "B"), camera(130, "C")];
    assert_eq!(camera_candidates(&sources, 124), vec![124, 122, 130]);
    assert_eq!(camera_candidates(&sources, 122), vec![122, 124, 130]);
}

#[test]
fn no_camera_id_with_no_cameras_is_not_found() {
    assert!(matches!(
        resolve_camera_node(&[], None),
        Err(CameraError::NotFound { .. })
    ));
}

#[test]
fn a_stream_setup_failure_with_no_holder_is_a_backend_error_that_keeps_its_source() {
    let err = camera_error_from_pipewire(
        "video-input-pw-247",
        PipewireError::StreamSetup {
            reason: "stream connect timed out".to_owned(),
        },
        &[],
    );
    assert!(
        matches!(err, CameraError::Backend { .. }),
        "expected Backend, got {err:?}"
    );
    let source = err.source().expect("Backend must keep its source");
    assert!(source.to_string().contains("timed out"));
}

#[test]
fn a_stream_setup_failure_while_another_process_holds_the_camera_is_busy() {
    let err = camera_error_from_pipewire(
        "video-input-pw-247",
        PipewireError::StreamSetup {
            reason: "stream connect timed out".to_owned(),
        },
        &[holder()],
    );
    match err {
        CameraError::Busy { device_id } => assert_eq!(device_id, "video-input-pw-247"),
        other => panic!("expected Busy, got {other:?}"),
    }
}

#[test]
fn an_init_failure_is_never_busy_even_when_a_holder_is_named() {
    let err = camera_error_from_pipewire(
        "video-input-pw-247",
        PipewireError::Init(pipewire::Error::CreationFailed),
        &[holder()],
    );
    assert!(
        matches!(err, CameraError::Backend { .. }),
        "expected Backend, got {err:?}"
    );
}
