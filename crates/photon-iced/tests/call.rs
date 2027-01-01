//! The call area: the status line for every call state, and the video pictures it keeps for
//! each track until the renderer draws them.

#![allow(clippy::expect_used)]

use std::sync::Arc;

#[cfg(unix)]
use photon_platform::call_media::{FrameSlot, SlotFrame};
#[cfg(unix)]
use photon_types::dmabuf::{DmaBufLayout, DmaBufLease, DmaBufPlane, LeaseKey, LeaseReturns};
use photon_types::{I420Frame, VideoFrame, VideoPicture};
use photon_api::calls::CamerasHeld;
use photon_api::calls::{CallFailure, CallStatus, CallVm, MissingServerVm, ParticipantRow};
#[cfg(unix)]
use photon_api::frames::GpuRefusal;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::frontend::CallView;
use photon_api::ids::{DeviceId, UserId};
use photon_core::call::frames::show;
#[cfg(unix)]
use photon_core::call::frames::{Rejected, show_frame};
use photon_iced::call::CallArea;
use photon_iced::video::{Picture, PictureFormat};

fn shows(area: &CallArea, text: &str) -> bool {
    let mut ui = iced_test::simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    ui.find(text).is_ok()
}

fn call(status: CallStatus) -> CallVm {
    CallVm {
        status,
        ..CallVm::default()
    }
}

fn target(track: VideoTrack) -> FrameTarget {
    FrameTarget {
        user: UserId::new("@bob:example.org"),
        device: DeviceId::new("BOBPHONE"),
        track,
    }
}

/// Each plane's bytes and stride.
fn planes(picture: &Picture) -> Vec<(Vec<u8>, usize)> {
    picture
        .planes()
        .expect("a CPU picture has planes")
        .iter()
        .map(|plane| (plane.data.to_vec(), plane.stride))
        .collect()
}

#[test]
fn low_bandwidth_says_why_nobodys_camera_shows() {
    for (cameras_held, line) in [
        (
            CamerasHeld::LowBandwidth,
            "In the call. Low bandwidth is on, so other people's cameras are off.",
        ),
        (
            CamerasHeld::WeakConnection,
            "In the call. Your connection is weak, so other people's cameras are off until it \
             gets better.",
        ),
    ] {
        let mut area = CallArea::default();
        area.show_call(&CallVm {
            cameras_held,
            ..call(CallStatus::Connected)
        });
        assert!(shows(&area, line), "{cameras_held:?} does not show {line:?}");
    }
}

#[test]
fn every_status_of_a_call_has_its_own_line() {
    let lines = [
        (CallStatus::Joining, "Joining the call…"),
        (CallStatus::Connected, "In the call."),
        (
            CallStatus::Reconnecting { attempt: 2 },
            "Reconnecting (try 2)…",
        ),
        (
            CallStatus::Failed(CallFailure::Busy),
            "You are already in a call. Leave it first.",
        ),
        (CallStatus::Leaving, "Leaving the call…"),
    ];
    for (status, line) in lines {
        let mut area = CallArea::default();
        area.show_call(&call(status.clone()));
        assert!(shows(&area, line), "{status:?} does not show {line:?}");
    }
}

#[test]
fn the_call_says_whose_media_server_it_cannot_reach_until_it_can() {
    let mut area = CallArea::default();
    area.show_call(&call(CallStatus::Connected));
    let notice = "Cannot reach the media server of far.test.";
    area.show_missing_servers(&[MissingServerVm {
        server: "far.test".into(),
        people: Arc::from([UserId::new("@dave:far.test")]),
        notice: notice.into(),
    }]);
    assert!(shows(&area, notice));
    area.show_missing_servers(&[]);
    assert!(!shows(&area, notice));
}

#[test]
fn the_call_lists_who_is_in_it() {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        participants: Arc::from([ParticipantRow {
            me: false,
            user: UserId::new("@bob:example.org"),
            speaking: true,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: photon_api::calls::LinkQuality::Fine,
        }]),
        ..call(CallStatus::Connected)
    });
    assert!(shows(&area, "bob"));
}

#[test]
fn an_rgba_picture_is_kept_for_its_track() {
    let camera = target(VideoTrack::Camera);
    let mut area = CallArea::default();
    let picture = VideoPicture::Rgba(VideoFrame {
        width: 2,
        height: 1,
        data: vec![1, 2, 3, 4, 5, 6, 7, 8],
        timestamp_us: 0,
    });
    show(area.frames(), &camera, picture).expect("a 2x1 RGBA picture is valid");

    let kept = area.video().picture(&camera).expect("the picture is kept").newest();
    assert_eq!((kept.width, kept.height), (2, 1));
    assert_eq!(kept.format, PictureFormat::Rgba);
    assert_eq!(planes(&kept), [(vec![1, 2, 3, 4, 5, 6, 7, 8], 8)]);
}

#[test]
fn a_padded_i420_picture_is_kept_in_the_decoders_buffer() {
    let camera = target(VideoTrack::Camera);
    let mut area = CallArea::default();
    // 2x2: Y rows padded to 4 bytes, U and V rows (1 byte each) padded to 3.
    let data = vec![
        10, 11, 0, 0, // Y row 0
        12, 13, 0, 0, // Y row 1
        20, 0, 0, // U
        30, 0, 0, // V
    ];
    let decoded = data.as_ptr();
    let frame = I420Frame::from_padded(2, 2, data, 4, 3, 0).expect("a valid padded frame");
    show(area.frames(), &camera, VideoPicture::I420(frame)).expect("the picture is valid");

    let kept = area.video().picture(&camera).expect("the picture is kept").newest();
    assert_eq!(kept.format, PictureFormat::I420);
    assert_eq!(
        planes(&kept),
        [
            (vec![10, 11, 0, 0, 12, 13, 0, 0], 4),
            (vec![20, 0, 0], 3),
            (vec![30, 0, 0], 3),
        ]
    );
    let luma = kept.planes().and_then(|planes| planes.first().copied());
    assert_eq!(
        luma.map(|plane| plane.data.as_ptr()),
        Some(decoded),
        "no copy between the decoder and the tile"
    );
}

#[test]
fn a_newer_picture_replaces_the_last_and_tracks_stay_apart() {
    let camera = target(VideoTrack::Camera);
    let screen = target(VideoTrack::Screen);
    let mut area = CallArea::default();
    let rgba = |fill| {
        VideoPicture::Rgba(VideoFrame {
            width: 1,
            height: 1,
            data: vec![fill; 4],
            timestamp_us: 0,
        })
    };
    show(area.frames(), &camera, rgba(1)).expect("valid");
    let first = area.video().picture(&camera).expect("kept").newest().generation;
    show(area.frames(), &camera, rgba(2)).expect("valid");
    show(area.frames(), &screen, rgba(9)).expect("valid");

    let camera_kept = area.video().picture(&camera).expect("kept").newest();
    assert_eq!(planes(&camera_kept), [(vec![2; 4], 4)]);
    assert_ne!(
        camera_kept.generation, first,
        "the renderer must see a new picture"
    );
    let screen_kept = area.video().picture(&screen).expect("kept").newest();
    assert_eq!(planes(&screen_kept), [(vec![9; 4], 4)]);
}

#[test]
fn clearing_a_track_forgets_its_picture() {
    let camera = target(VideoTrack::Camera);
    let mut area = CallArea::default();
    let picture = VideoPicture::Rgba(VideoFrame {
        width: 1,
        height: 1,
        data: vec![7; 4],
        timestamp_us: 0,
    });
    show(area.frames(), &camera, picture).expect("valid");
    photon_api::frames::FrameSink::clear(area.frames(), &camera);
    assert!(area.video().picture(&camera).is_none());
}

#[cfg(unix)]
/// A lease on `/dev/null`: enough for a sink that refuses before touching the buffer.
fn lease(returns: &LeaseReturns) -> DmaBufLease {
    let fd = std::fs::File::open("/dev/null").expect("/dev/null opens");
    returns
        .lend(
            LeaseKey {
                generation: 1,
                surface: 3,
            },
            DmaBufLayout {
                fourcc: u32::from_le_bytes(*b"NV12"),
                modifier: 0,
                width: 64,
                height: 64,
            },
            vec![fd.into()],
            &[
                DmaBufPlane {
                    object: 0,
                    offset: 0,
                    pitch: 64,
                },
                DmaBufPlane {
                    object: 0,
                    offset: 4096,
                    pitch: 64,
                },
            ],
        )
        .expect("a two-plane lease")
}

/// Before iced has drawn the call area, its device is not connected: the frame is handed
/// back, and on Linux the track is left on the GPU path for the next one.
#[cfg(unix)]
#[test]
fn gpu_frames_before_the_device_connects_are_handed_back_and_the_track_kept() {
    let camera = target(VideoTrack::Camera);
    let mut area = CallArea::default();
    let returns = LeaseReturns::default();
    let slot = FrameSlot::default();
    let shown = show_frame(
        area.frames(),
        &camera,
        &slot,
        SlotFrame::Gpu(lease(&returns)),
    );
    let linux = cfg!(target_os = "linux");
    let reason = if linux {
        GpuRefusal::NotReady
    } else {
        GpuRefusal::NotOnThisPlatform
    };
    assert_eq!(shown, Err(Rejected::GpuRefused(reason)));
    assert_eq!(returns.returned().count(), 1, "the surface goes back");
    assert_eq!(
        slot.takes_gpu_frames(),
        linux,
        "Linux offers the next frame to the GPU"
    );
    assert!(area.video().picture(&camera).is_none());
}

#[test]
fn the_status_line_says_how_long_the_call_has_run_from_its_first_minute() {
    let mut area = CallArea::default();
    for (minutes, line) in [
        (None, "In the call."),
        (Some(0), "In the call."),
        (Some(7), "In the call. 7 min"),
        (Some(60), "In the call. 1 h 0 min"),
        (Some(125), "In the call. 2 h 5 min"),
    ] {
        area.show_call(&CallVm {
            minutes,
            ..call(CallStatus::Connected)
        });
        assert!(shows(&area, line), "{minutes:?}");
    }
}
