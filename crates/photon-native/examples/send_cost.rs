//! What sending costs this process where the work can be waste: the self-view of a share while
//! nobody can see it, and a microphone nobody speaks into.
//!
//! ```bash
//! cargo run --release -p photon-native --example send_cost -- 10
//! cargo run --release -p photon-native --example send_cost -- 10 mic-silent
//! ```
//!
//! Prints each case's CPU use as a share of one core, and what it sent. The shares are not
//! encoded, so what is left is the handling of the pictures. The first argument is the seconds
//! to run each case for; the second names one case. `camera_cost` measures the camera.

#![allow(
    clippy::print_stdout,
    clippy::expect_used,
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "a measuring tool over fixed, made-up pictures and sound"
)]

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("the native send pipeline is Linux only");
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use photon_core::call::controls::MediaTap;
    use photon_core::call::media_pipeline::MediaPipeline;
    use photon_native::native_encoders::NativeCallEncoders;
    use photon_platform::call_media::{FrameSlot, MediaWriter, TrackKind, WriteError};
    use photon_platform::codec::{CodecImpl, EncoderError};
    use photon_platform::{
        AudioTuning, CallAudioEncoder, CallEncoders, CallPacket, CallVideoConfig, CallVideoEncoder,
    };
    use photon_types::{AudioFrame, I420Frame, MjpegFrame, PlaintextMedia, VideoPicture};

    /// Counts what would be sent.
    #[derive(Default)]
    struct Sink {
        packets: AtomicU64,
        bytes: AtomicU64,
    }

    impl MediaWriter for Sink {
        fn write(&self, _: TrackKind, media: PlaintextMedia) -> Result<(), WriteError> {
            self.packets.fetch_add(1, Ordering::Relaxed);
            self.bytes.fetch_add(media.len() as u64, Ordering::Relaxed);
            Ok(())
        }
    }

    impl Sink {
        fn sent(&self) -> (u64, u64) {
            (
                self.packets.load(Ordering::Relaxed),
                self.bytes.load(Ordering::Relaxed),
            )
        }
    }

    /// The real sound encoders, and a video encoder that does nothing.
    struct NoVideo;

    struct Nothing;

    impl CallVideoEncoder for Nothing {
        fn implementation(&self) -> CodecImpl {
            CodecImpl::Software {
                codec: "nothing".to_owned(),
            }
        }
        fn request_keyframe(&mut self) {}
        fn encode(&mut self, _: &I420Frame) -> Result<Vec<CallPacket>, EncoderError> {
            Ok(Vec::new())
        }
        fn encode_mjpeg(&mut self, _: &[u8]) -> Option<Result<Vec<CallPacket>, EncoderError>> {
            None
        }
    }

    impl CallEncoders for NoVideo {
        fn video_encoder(
            &self,
            _: CallVideoConfig,
        ) -> Result<Box<dyn CallVideoEncoder>, EncoderError> {
            Ok(Box::new(Nothing))
        }
        fn opus_encoder(
            &self,
            sample_rate: u32,
            channels: u16,
            tuning: AudioTuning,
        ) -> Result<Box<dyn CallAudioEncoder>, EncoderError> {
            NativeCallEncoders.opus_encoder(sample_rate, channels, tuning)
        }
        fn rgba_to_i420(&self, width: u32, height: u32, rgba: &[u8]) -> I420Frame {
            NativeCallEncoders.rgba_to_i420(width, height, rgba)
        }
        fn scale_i420(&self, frame: &I420Frame, width: u32, height: u32) -> Option<I420Frame> {
            NativeCallEncoders.scale_i420(frame, width, height)
        }
        fn decode_mjpeg(&self, jpeg: &MjpegFrame) -> Option<I420Frame> {
            NativeCallEncoders.decode_mjpeg(jpeg)
        }
        fn resample(&self, samples: &[f32], channels: u16, from: u32, to: u32) -> Vec<f32> {
            NativeCallEncoders.resample(samples, channels, from, to)
        }
    }

    /// CPU time each thread whose name holds `name` has used, together, in milliseconds.
    fn used(name: &str) -> f64 {
        std::fs::read_dir("/proc/self/task")
            .expect("procfs")
            .flatten()
            .filter(|task| {
                std::fs::read_to_string(task.path().join("comm"))
                    .is_ok_and(|comm| comm.contains(name))
            })
            .filter_map(|task| {
                let stat = std::fs::read_to_string(task.path().join("schedstat")).ok()?;
                stat.split(' ').next()?.parse::<f64>().ok()
            })
            .sum::<f64>()
            / 1e6
    }

    /// Calls `each` at `rate` a second for `count` times. How long that took, in milliseconds.
    fn paced(count: u32, rate: u32, mut each: impl FnMut(u32)) -> f64 {
        let start = Instant::now();
        let interval = Duration::from_secs(1) / rate;
        for n in 0..count {
            each(n);
            std::thread::sleep(
                (start + interval * (n + 1)).saturating_duration_since(Instant::now()),
            );
        }
        start.elapsed().as_secs_f64() * 1e3
    }

    fn report(name: &str, thread: &str, wall: f64, before: f64, sink: &Sink, sent: (u64, u64)) {
        let (packets, bytes) = sink.sent();
        println!(
            "{name:<24} {:.2}% of a core, {:.1} packets/s, {:.1} kbit/s",
            (used(thread) - before) / wall * 100.0,
            (packets - sent.0) as f64 / wall * 1e3,
            (bytes - sent.1) as f64 * 8.0 / wall,
        );
    }

    fn share(name: &str, seconds: u32, watched: bool) {
        const RATE: u32 = 60;
        let (width, height) = (1920, 1080);
        let luma = vec![120; (width * height) as usize];
        let chroma = vec![128; (width * height / 4) as usize];
        let picture =
            I420Frame::from_planes(width, height, &luma, &chroma, &chroma, 0).expect("a picture");
        let preview = FrameSlot::default();
        preview.set_watched(watched);
        let sink = Arc::new(Sink::default());
        let pipeline =
            MediaPipeline::start_with_previews(Arc::new(NoVideo), None, Some(preview.clone()))
                .expect("the pipeline starts");
        pipeline.bind(Some(Arc::clone(&sink) as Arc<dyn MediaWriter>));
        let feed = pipeline.screen_sink();
        let mut each = |_| {
            feed(VideoPicture::I420(picture.clone()));
            drop(preview.take());
        };
        paced(RATE, RATE, &mut each);
        let (before, sent) = (used("screen"), sink.sent());
        let wall = paced(RATE * seconds, RATE, &mut each);
        report(name, "screen", wall, before, &sink, sent);
    }

    /// A room with a faint hiss, and with `speaks` somebody talking half the time.
    fn microphone(name: &str, seconds: u32, speaks: bool) {
        const RATE: u32 = 50;
        let sink = Arc::new(Sink::default());
        let pipeline = MediaPipeline::start(Arc::new(NoVideo)).expect("the pipeline starts");
        pipeline.bind(Some(Arc::clone(&sink) as Arc<dyn MediaWriter>));
        let feed = pipeline.audio_sink();
        let mut seed = 1_u32;
        let mut each = |n: u32| {
            let talking = speaks && n % 100 < 50;
            let data = (0..960_u32)
                .map(|i| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let hiss = ((seed >> 16) as f32 / 65_536.0 - 0.5) * 0.002;
                    let at = (n * 960 + i) as f32 / 48_000.0;
                    let turn = at * std::f32::consts::TAU;
                    let voice = 0.5_f32.mul_add((turn * 720.0).sin(), (turn * 180.0).sin());
                    if talking {
                        voice.mul_add(0.2, hiss)
                    } else {
                        hiss
                    }
                })
                .collect();
            feed(AudioFrame {
                sample_rate: 48_000,
                channels: 1,
                data,
                timestamp_us: 0,
            });
        };
        paced(RATE, RATE, &mut each);
        let (before, sent) = (used("audio"), sink.sent());
        let wall = paced(RATE * seconds, RATE, &mut each);
        report(name, "audio", wall, before, &sink, sent);
    }

    pub fn main() {
        let mut args = std::env::args().skip(1);
        let seconds = args.next().and_then(|a| a.parse().ok()).unwrap_or(10);
        let only = args.next();
        let wanted = |name: &str| only.as_deref().is_none_or(|only| only == name);
        for (name, watched) in [("share-watched", true), ("share-hidden", false)] {
            if wanted(name) {
                share(name, seconds, watched);
            }
        }
        for (name, speaks) in [("mic-silent", false), ("mic-half-talking", true)] {
            if wanted(name) {
                microphone(name, seconds, speaks);
            }
        }
    }
}
