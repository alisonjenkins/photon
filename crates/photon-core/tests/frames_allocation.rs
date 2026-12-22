//! Showing a frame allocates nothing in the contract (spec 016 T049, FR-020).
//!
//! The core checks a picture and moves it to the GUI, planes on the stack. A `Vec` of planes,
//! a cloned target or a copy of the picture added on that path would cost an allocation
//! per frame, sixty times a second per tile, and every other test would still pass.
//!
//! A separate test binary with one test: dhat's allocator is global, so other tests running
//! beside it would be counted too.

#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, reason = "a test that cannot set up should stop")]

use photon_types::{I420Frame, VideoFrame, VideoPicture};
use photon_api::frames::{
    CpuPicture, FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal, VideoTrack,
};
use photon_api::ids::{DeviceId, UserId};
use photon_core::call::frames;

#[global_allocator]
static ALLOCATOR: dhat::Alloc = dhat::Alloc;

/// A GUI that looks at every byte it is given and keeps nothing.
#[derive(Default)]
struct Summing(u64);

impl FrameSink for Summing {
    type Gpu = ();

    fn show_picture(&mut self, _: &FrameTarget, picture: CpuPicture) {
        for plane in picture.planes().iter() {
            self.0 = plane
                .data
                .iter()
                .fold(self.0, |sum, byte| sum.wrapping_add(u64::from(*byte)));
        }
    }

    fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
        GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
    }

    fn clear(&mut self, _: &FrameTarget) {}
}

/// Frames shown after the first, which may warm up anything lazy.
const FRAMES: u64 = 120;

#[test]
fn showing_a_frame_allocates_nothing() {
    // dhat writes its report when the profiler drops; keep it out of the source tree.
    let _profiler = dhat::Profiler::builder()
        .testing()
        .file_name(concat!(
            env!("CARGO_TARGET_TMPDIR"),
            "/frames-dhat-heap.json"
        ))
        .build();
    let target = FrameTarget {
        user: UserId::new("@a:example.org"),
        device: DeviceId::new("DEVICE"),
        track: VideoTrack::Camera,
    };
    let i420 = || {
        VideoPicture::I420(
            I420Frame::from_padded(64, 48, vec![1; 64 * 48 + 2 * 32 * 24], 64, 32, 0)
                .expect("a valid picture"),
        )
    };
    let rgba = || {
        VideoPicture::Rgba(VideoFrame {
            width: 8,
            height: 8,
            data: vec![2; 8 * 8 * 4],
            timestamp_us: 0,
        })
    };
    // The decoder's allocations, made before counting starts.
    let decoded: Vec<_> = (0..FRAMES).flat_map(|_| [i420(), rgba()]).collect();
    let mut sink = Summing::default();
    frames::show(&mut sink, &target, i420()).expect("shown");
    frames::show(&mut sink, &target, rgba()).expect("shown");

    let before = dhat::HeapStats::get();
    for picture in decoded {
        frames::show(&mut sink, &target, picture).expect("shown");
    }
    let after = dhat::HeapStats::get();

    dhat::assert_eq!(after.total_blocks, before.total_blocks);
    assert!(sink.0 > 0, "the sink saw the pixels");
}
