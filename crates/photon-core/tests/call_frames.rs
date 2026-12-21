//! The frame pump over the fake call owner: a remote track's frame reaches the frontend's
//! sink, and a track that left has its tile cleared. No device or network is opened.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use elementium_platform::call_media::TrackKind;
use elementium_types::{VideoFrame, VideoPicture};
use photon_api::frames::{FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal, LentPicture};
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::tiles::TileTrack;

/// What the pump asked of the sink, in order.
#[derive(Debug, Default)]
struct Recorder {
    shown: Vec<(FrameTarget, u32, u32)>,
    cleared: Vec<FrameTarget>,
}

impl FrameSink for Recorder {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: LentPicture<'_>) {
        self.shown
            .push((target.clone(), picture.width(), picture.height()));
    }

    fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
        GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
    }

    fn clear(&mut self, target: &FrameTarget) {
        self.cleared.push(target.clone());
    }
}

fn remote_camera(call: &Call) -> Option<TileTrack> {
    call.detail()
        .tiles
        .into_iter()
        .find(|tile| tile.participant.is_some() && tile.kind == TrackKind::Camera)
}

fn picture() -> VideoPicture {
    VideoPicture::Rgba(VideoFrame {
        width: 4,
        height: 2,
        data: vec![0; 32],
        timestamp_us: 0,
    })
}

#[test]
fn a_remote_cameras_frame_reaches_the_sink() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(
        call.run_until(|_| remote_camera(&call).is_some()),
        "no remote camera tile"
    );
    let camera = remote_camera(&call).expect("the remote camera");
    let mut sink = Recorder::default();
    call.shared.show_frames(&mut sink);
    assert!(
        sink.shown.is_empty(),
        "nothing decoded yet: {:?}",
        sink.shown
    );

    camera.slot.put(picture());
    call.shared.show_frames(&mut sink);

    assert_eq!(sink.shown, vec![(camera.target, 4, 2)]);
    call.shared.show_frames(&mut sink);
    assert_eq!(sink.shown.len(), 1, "a frame is shown once");
}

#[test]
fn a_track_that_left_has_its_tile_cleared() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(
        call.run_until(|_| remote_camera(&call).is_some()),
        "no remote camera tile"
    );
    let camera = remote_camera(&call).expect("the remote camera");
    let mut sink = Recorder::default();
    call.shared.show_frames(&mut sink);

    harness.set_participants(Vec::new());
    assert!(
        call.run_until(|_| remote_camera(&call).is_none()),
        "the peer never left"
    );
    camera.slot.put(picture());
    call.shared.show_frames(&mut sink);

    assert_eq!(sink.cleared, vec![camera.target.clone()]);
    assert!(
        sink.shown.is_empty(),
        "a frame of a track that left is not shown"
    );
    assert!(
        camera.slot.take().is_none(),
        "the frame left waiting is dropped"
    );
}
