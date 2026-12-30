//! What a running camera costs this process, stage by stage of the call's camera pipeline.
//!
//! Feeds the real pipeline (real encoders, the real background effect) a made-up camera at
//! 30 pictures a second and prints each thread's CPU use, for a run without a camera, a call
//! or a window:
//!
//! ```bash
//! cargo run --release -p photon-native --example camera_cost -- 10
//! cargo run --release -p photon-native --example camera_cost -- 10 picture-i420-720
//! ```
//!
//! The `h264` cases use the GPU where it encodes H.264, and `*-jpeg-1080-h264` is what a call
//! does with a camera that sends JPEG.
//!
//! The `sizes` cases send the camera in every size, `quarter` ones in the smallest alone.
//!
//! The first argument is the seconds to run each case for; the second names one case.

#![allow(
    clippy::print_stdout,
    clippy::expect_used,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::suboptimal_flops,
    reason = "a measuring tool over fixed, made-up pictures"
)]

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("the native camera pipeline is Linux only");
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use photon_core::call::controls::MediaTap;
    use photon_core::call::media_pipeline::MediaPipeline;
    use photon_core::camera_effect::CameraEffectControl;
    use photon_native::camera_effects::NativeCameraEffects;
    use photon_native::native_encoders::NativeCallEncoders;
    use photon_platform::call_media::{FrameSlot, MediaWriter, SentSize, TrackKind, WriteError};
    use photon_platform::camera_effect::Backdrop;
    use photon_platform::codec::VideoCodec;
    use photon_types::{I420Frame, MjpegFrame, PlaintextMedia, VideoPicture};

    const FPS: u32 = 30;
    const PICTURES: usize = 30;

    /// Takes every packet and drops it.
    struct Sink {
        codec: VideoCodec,
        wanted: &'static [SentSize],
    }

    impl MediaWriter for Sink {
        fn write(&self, _: TrackKind, _: PlaintextMedia) -> Result<(), WriteError> {
            Ok(())
        }
        fn video_codec(&self, _: TrackKind) -> VideoCodec {
            self.codec
        }
        fn wants(&self, _: TrackKind, size: SentSize) -> bool {
            self.wanted.contains(&size)
        }
        fn write_smaller(
            &self,
            _: TrackKind,
            _: SentSize,
            _: PlaintextMedia,
        ) -> Result<(), WriteError> {
            Ok(())
        }
    }

    /// A person-shaped blob swaying in front of a lit room, with a little sensor noise.
    fn rgb(width: u32, height: u32, index: usize) -> Vec<u8> {
        let (w, h) = (width as usize, height as usize);
        let sway = ((index as f32) / PICTURES as f32 * std::f32::consts::TAU).sin() * 0.05;
        let mut seed = 0x9e37_79b9_u32.wrapping_add(index as u32);
        let mut out = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 29) as f32 - 4.0;
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                let head = ((fx - 0.5 - sway) / 0.10).powi(2) + ((fy - 0.35) / 0.20).powi(2);
                let body = ((fx - 0.5 - sway) / 0.26).powi(2) + ((fy - 1.0) / 0.45).powi(2);
                let base = if head < 1.0 {
                    [205.0, 160.0, 135.0]
                } else if body < 1.0 {
                    [50.0, 60.0, 95.0]
                } else {
                    let light = 100.0 + 80.0 * (1.0 - fy) * (0.4 + 0.6 * fx);
                    let shelf = if (fx * 9.0).fract() < 0.12 {
                        -30.0
                    } else {
                        0.0
                    };
                    [light + shelf, light + shelf - 5.0, light + shelf - 15.0]
                };
                out.extend(base.map(|v: f32| (v + noise).clamp(0.0, 255.0) as u8));
            }
        }
        out
    }

    fn pictures(jpeg: bool, width: u32, height: u32) -> Vec<VideoPicture> {
        (0..PICTURES)
            .map(|index| {
                let rgb = rgb(width, height, index);
                if jpeg {
                    let mut bytes = Vec::new();
                    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
                        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
                        .expect("a JPEG");
                    return VideoPicture::Mjpeg(MjpegFrame::new(width, height, bytes, 0));
                }
                let rgba: Vec<u8> = rgb
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2], 255])
                    .collect();
                VideoPicture::I420(photon_codec::rgba_to_i420(width, height, &rgba))
            })
            .collect()
    }

    /// CPU time each thread has used, in milliseconds, by name.
    fn threads() -> BTreeMap<String, f64> {
        let mut out = BTreeMap::new();
        for task in std::fs::read_dir("/proc/self/task")
            .expect("procfs")
            .flatten()
        {
            let read = |file| std::fs::read_to_string(task.path().join(file)).unwrap_or_default();
            let ran = read("schedstat")
                .split(' ')
                .next()
                .and_then(|ns| ns.parse::<f64>().ok())
                .unwrap_or(0.0);
            *out.entry(read("comm").trim().to_owned()).or_insert(0.0) += ran / 1e6;
        }
        out
    }

    struct Case {
        name: &'static str,
        jpeg: bool,
        size: (u32, u32),
        codec: VideoCodec,
        wanted: &'static [SentSize],
        backdrop: Option<Backdrop>,
    }

    fn run(case: &Case, seconds: u32) {
        let frames = pictures(case.jpeg, case.size.0, case.size.1);
        let effects = Arc::new(CameraEffectControl::default());
        effects.set_backends(NativeCameraEffects::shared());
        effects.set(case.backdrop.clone());
        let preview = FrameSlot::default();
        let pipeline = MediaPipeline::start_with_effects(
            Arc::new(NativeCallEncoders),
            Some(preview.clone()),
            None,
            Arc::default(),
            effects,
        )
        .expect("the pipeline starts");
        pipeline.bind(Some(Arc::new(Sink {
            codec: case.codec,
            wanted: case.wanted,
        })));
        let sink = pipeline.video_sink();
        let interval = Duration::from_secs(1) / FPS;
        let feed = |count: u32| {
            let start = Instant::now();
            for n in 0..count {
                sink(frames[n as usize % frames.len()].clone());
                std::thread::sleep(
                    (start + interval * (n + 1)).saturating_duration_since(Instant::now()),
                );
                drop(preview.take());
            }
            start.elapsed().as_secs_f64() * 1e3
        };
        // The encoder and the model start in the first second, which is not counted.
        feed(FPS);
        let before = threads();
        let wall = feed(FPS * seconds);
        let after = threads();
        let used: Vec<_> = after
            .iter()
            .map(|(name, ms)| (name, ms - before.get(name).copied().unwrap_or(0.0)))
            .filter(|(_, ms)| ms / wall > 0.002)
            .map(|(name, ms)| format!("{name} {:.1}%", ms / wall * 100.0))
            .collect();
        println!("{:<26} {}", case.name, used.join(", "));
    }

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let seconds = args.next().and_then(|a| a.parse().ok()).unwrap_or(10);
        let only = args.next();
        let grey = |w: u32, h: u32| {
            let luma = vec![120; (w * h) as usize];
            let chroma = vec![128; (w * h / 4) as usize];
            Arc::new(I420Frame::from_planes(w, h, &luma, &chroma, &chroma, 0).expect("a picture"))
        };
        let picture = || Some(Backdrop::Picture(grey(640, 360)));
        let blur = || Some(Backdrop::Blur { strong: true });
        let (hd, full) = ((1280, 720), (1920, 1080));
        let case = |name, jpeg, size, codec, backdrop| Case {
            name,
            jpeg,
            size,
            codec,
            wanted: &[SentSize::Full],
            backdrop,
        };
        let sent = |wanted, case| Case { wanted, ..case };
        let (vp8, h264) = (VideoCodec::Vp8, VideoCodec::H264);
        for case in [
            case("plain-i420-720", false, hd, vp8, None),
            sent(
                &SentSize::ALL,
                case("plain-i420-720-sizes", false, hd, vp8, None),
            ),
            sent(
                &[SentSize::Quarter],
                case("plain-i420-720-quarter", false, hd, vp8, None),
            ),
            case("plain-i420-720-h264", false, hd, h264, None),
            sent(
                &SentSize::ALL,
                case("plain-i420-720-h264-sizes", false, hd, h264, None),
            ),
            case("plain-jpeg-720", true, hd, vp8, None),
            case("plain-jpeg-1080", true, full, vp8, None),
            case("plain-jpeg-1080-h264", true, full, h264, None),
            sent(
                &SentSize::ALL,
                case("plain-jpeg-1080-sizes", true, full, vp8, None),
            ),
            case("picture-jpeg-1080-h264", true, full, h264, picture()),
            case("blur-jpeg-1080-h264", true, full, h264, blur()),
            case("plain-i420-1080", false, full, vp8, None),
            case("picture-i420-720", false, hd, vp8, picture()),
            case("picture-jpeg-720", true, hd, vp8, picture()),
            case("picture-jpeg-1080", true, full, vp8, picture()),
            case("blur-i420-720", false, hd, vp8, blur()),
        ] {
            if only.as_deref().is_none_or(|name| name == case.name) {
                run(&case, seconds);
            }
        }
    }
}
