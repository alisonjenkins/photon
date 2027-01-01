//! The microphone and camera a call opens, and the way a test keeps them off real hardware.
//!
//! A real build opens the signed-in user's default microphone and the first camera.
//! A test must not: it sets `PHOTON_TEST_SYNTHETIC_MEDIA=1` on an app built with the
//! `test-control` feature, and then the camera is a generated moving pattern, the microphone
//! must be a file (`PHOTON_FAKE_MIC`, played by `photon-media`) and no device is
//! enumerated. Without the feature the variable is not read at all.
//!
//! Decided overnight, review: the synthetic switch lives in the call's device types rather
//! than in `platform.rs`, because a call builds its own devices (`call/real.rs`) and never
//! uses the ones `build_backends` makes. A synthetic microphone with no `PHOTON_FAKE_MIC`
//! fails the capture instead of falling back to the real one.

#[cfg(target_os = "android")]
use phone_camera::PhoneCamera as PlatformCamera;
#[cfg(target_os = "linux")]
use photon_media::camera::PipewireCameraBackend as PlatformCamera;
use photon_media::device_enumeration::CpalAudioDevices;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
use photon_media::nokhwa_camera::NokhwaCameraBackend as PlatformCamera;
use photon_platform::BoxFuture;
use photon_platform::capture::{AudioFrameSink, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{
    AudioDeviceError, AudioDevices, AudioDevicesCaps, AudioPlayback, CameraBackend, CameraCaps,
    CameraError,
};
use photon_types::MediaDevice;

/// Whether the microphone may open, given whether the person allows it. When they do not,
/// `ask` puts the question to them and this refuses, so that trying again after they allow it
/// opens the microphone.
#[cfg(any(target_os = "android", test))]
fn microphone_gate<E>(
    allowed: Result<bool, E>,
    ask: impl FnOnce() -> Result<(), E>,
) -> Result<(), AudioDeviceError>
where
    E: std::error::Error + Send + Sync + 'static,
{
    match allowed {
        Ok(true) => Ok(()),
        Ok(false) => {
            if let Err(error) = ask() {
                tracing::warn!(%error, "could not ask to use the microphone");
            }
            Err(AudioDeviceError::PermissionDenied)
        }
        Err(error) => Err(AudioDeviceError::Backend {
            source: Box::new(error),
        }),
    }
}

/// The phone's cameras, asking the person to allow them first. Asking is JNI, which stays in
/// this crate.
#[cfg(target_os = "android")]
mod phone_camera {
    use photon_media::android_camera::AndroidCameraBackend;
    use photon_platform::BoxFuture;
    use photon_platform::capture::{CaptureHandle, VideoFrameSink};
    use photon_platform::devices::{CameraBackend, CameraCaps, CameraError};
    use photon_types::MediaDevice;

    use crate::phone::{Permission, ask_for, is_allowed};

    #[derive(Debug, Clone, Copy)]
    pub struct PhoneCamera;

    /// An error until the person has allowed the camera; asking them does not wait for the
    /// answer, so they turn the camera on again after it.
    fn allowed() -> Result<(), CameraError> {
        let failed = |error: jni::errors::Error| CameraError::Backend {
            source: error.into(),
        };
        if is_allowed(Permission::Camera).map_err(failed)? {
            return Ok(());
        }
        ask_for(Permission::Camera).map_err(failed)?;
        Err(CameraError::PermissionDenied)
    }

    impl CameraBackend for PhoneCamera {
        fn capabilities(&self) -> CameraCaps {
            AndroidCameraBackend.capabilities()
        }

        fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
            Box::pin(async { AndroidCameraBackend.list().await })
        }

        fn start(
            &self,
            device_id: Option<String>,
            sink: VideoFrameSink,
        ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
            Box::pin(async move {
                allowed()?;
                AndroidCameraBackend.start(device_id, sink).await
            })
        }
    }
}

/// The environment variable that turns synthetic media on in a `test-control` build.
pub const SYNTHETIC_MEDIA_ENV: &str = "PHOTON_TEST_SYNTHETIC_MEDIA";

/// Whether this process was asked for synthetic media, and is allowed to honour it.
#[must_use]
pub fn synthetic_requested() -> bool {
    cfg!(feature = "test-control") && is_on(std::env::var(SYNTHETIC_MEDIA_ENV).ok().as_deref())
}

fn is_on(value: Option<&str>) -> bool {
    value == Some("1")
}

/// The call's audio devices: the platform's, or the file-fed microphone of a test.
#[derive(Debug, Clone, Copy)]
pub struct CallAudio {
    platform: CpalAudioDevices,
    synthetic: bool,
}

impl CallAudio {
    /// The platform devices, or the synthetic ones when [`synthetic_requested`].
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            platform: CpalAudioDevices,
            synthetic: synthetic_requested(),
        }
    }

    #[cfg(test)]
    const fn synthetic() -> Self {
        Self {
            platform: CpalAudioDevices,
            synthetic: true,
        }
    }
}

impl AudioDevices for CallAudio {
    fn capabilities(&self) -> AudioDevicesCaps {
        if self.synthetic {
            return AudioDevicesCaps {
                input: true,
                output: false,
                select_output: false,
            };
        }
        self.platform.capabilities()
    }

    fn list_inputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        if self.synthetic {
            return Box::pin(async { Ok(Vec::new()) });
        }
        self.platform.list_inputs()
    }

    fn list_outputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        if self.synthetic {
            return Box::pin(async { Ok(Vec::new()) });
        }
        self.platform.list_outputs()
    }

    fn start_capture(
        &self,
        device_id: Option<String>,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, AudioDeviceError>> {
        // The platform capture plays `PHOTON_FAKE_MIC` instead of a device whenever it is
        // set; refusing here when it is not is what keeps a synthetic run off the real one.
        if self.synthetic && photon_media::fake_mic::requested().is_none() {
            return Box::pin(async {
                Err(AudioDeviceError::Backend {
                    source: "synthetic media is on but PHOTON_FAKE_MIC is not set; \
                             refusing to open a real microphone"
                        .into(),
                })
            });
        }
        Box::pin(async move {
            #[cfg(target_os = "android")]
            microphone_gate(
                crate::phone::is_allowed(crate::phone::Permission::Microphone),
                || crate::phone::ask_for(crate::phone::Permission::Microphone),
            )?;
            self.platform.start_capture(device_id, sink).await
        })
    }

    fn start_playback(
        &self,
        device_id: Option<String>,
    ) -> BoxFuture<'_, Result<AudioPlayback, AudioDeviceError>> {
        if self.synthetic {
            return Box::pin(async {
                Err(AudioDeviceError::Unsupported {
                    direction: "output",
                })
            });
        }
        self.platform.start_playback(device_id)
    }
}

/// The call's camera: the platform's, or a generated picture for a test.
#[derive(Debug, Clone, Copy)]
pub enum CallCamera {
    Platform(PlatformCamera),
    #[cfg(feature = "test-control")]
    Synthetic,
}

impl CallCamera {
    /// The platform camera, or the generated one when [`synthetic_requested`].
    #[must_use]
    // Only `const`-able when the synthetic branch is compiled out.
    #[cfg_attr(not(feature = "test-control"), expect(clippy::missing_const_for_fn))]
    pub fn from_env() -> Self {
        #[cfg(feature = "test-control")]
        if synthetic_requested() {
            return Self::Synthetic;
        }
        Self::Platform(PlatformCamera)
    }
}

impl CameraBackend for CallCamera {
    fn capabilities(&self) -> CameraCaps {
        match self {
            Self::Platform(camera) => camera.capabilities(),
            #[cfg(feature = "test-control")]
            Self::Synthetic => CameraCaps { available: true },
        }
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        match self {
            Self::Platform(camera) => camera.list(),
            #[cfg(feature = "test-control")]
            Self::Synthetic => Box::pin(async { Ok(Vec::new()) }),
        }
    }

    fn start(
        &self,
        device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        match self {
            Self::Platform(camera) => camera.start(device_id, sink),
            #[cfg(feature = "test-control")]
            Self::Synthetic => Box::pin(async move { Ok(synthetic::start(sink)) }),
        }
    }
}

#[cfg(feature = "test-control")]
pub mod synthetic {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use photon_platform::capture::{CaptureHandle, CaptureStopError, VideoFrameSink};
    use photon_types::VideoFrame;

    pub const WIDTH: u32 = 320;
    pub const HEIGHT: u32 = 240;
    /// Frames per second of the generated picture.
    const FPS: u64 = 15;
    /// Width of the moving bar, and how many pixels it advances per frame.
    const BAR: u32 = 32;
    const STEP: u32 = 8;

    /// One RGBA frame: a grey field with a white bar at horizontal position `phase`, wrapping.
    /// Successive phases differ, so a receiver can tell a live picture from a frozen one.
    #[must_use]
    pub fn frame(phase: u32, timestamp_us: u64) -> VideoFrame {
        let mut data = Vec::with_capacity(
            usize::try_from(WIDTH.saturating_mul(HEIGHT).saturating_mul(4)).unwrap_or(0),
        );
        let start = phase % WIDTH;
        for _row in 0..HEIGHT {
            for x in 0..WIDTH {
                let offset = x.saturating_add(WIDTH).saturating_sub(start) % WIDTH;
                let value = if offset < BAR { 255 } else { 64 };
                data.extend_from_slice(&[value, value, value, 255]);
            }
        }
        VideoFrame {
            width: WIDTH,
            height: HEIGHT,
            data,
            timestamp_us,
        }
    }

    /// Deliver a frame to `sink` every `1/FPS` s until the handle is stopped.
    pub fn start(sink: VideoFrameSink) -> CaptureHandle {
        tracing::warn!("synthetic media: the camera is a generated pattern; no camera is opened");
        paced(
            "camera-synthetic",
            Duration::from_millis(1000 / FPS),
            move |count, micros| (*sink)(frame(count.wrapping_mul(STEP), micros).into()),
        )
    }

    /// Call `tick(count, micros_since_start)` every `period` on a thread of its own until the
    /// returned handle is stopped.
    pub fn paced(
        name: &str,
        period: Duration,
        mut tick: impl FnMut(u32, u64) + Send + 'static,
    ) -> CaptureHandle {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let label = name.to_owned();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let begun = Instant::now();
                let mut count: u32 = 0;
                while !flag.load(Ordering::Relaxed) {
                    let micros = u64::try_from(begun.elapsed().as_micros()).unwrap_or(u64::MAX);
                    tick(count, micros);
                    count = count.wrapping_add(1);
                    // A fixed schedule from the start instant, so the rate does not drift.
                    let due = period.saturating_mul(count);
                    if let Some(wait) = due.checked_sub(begun.elapsed()) {
                        std::thread::sleep(wait);
                    }
                }
            });
        CaptureHandle::new(move || {
            stop.store(true, Ordering::Relaxed);
            match thread {
                Ok(handle) => handle.join().map_err(|_| CaptureStopError::Backend {
                    source: format!("synthetic {label} thread panicked").into(),
                }),
                Err(error) => Err(CaptureStopError::Backend {
                    source: Box::new(error),
                }),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_value_one_turns_synthetic_media_on() {
        assert!(is_on(Some("1")));
        assert!(!is_on(None));
        assert!(!is_on(Some("")));
        assert!(!is_on(Some("0")));
        assert!(!is_on(Some("true")));
    }

    #[test]
    fn an_allowed_microphone_opens_without_asking() {
        let mut asked = 0;
        let gate = microphone_gate::<std::io::Error>(Ok(true), || {
            asked += 1;
            Ok(())
        });
        assert!(gate.is_ok(), "{gate:?}");
        assert_eq!(asked, 0);
    }

    #[test]
    fn a_microphone_not_yet_allowed_is_asked_for_once_and_refused() {
        let mut asked = 0;
        let gate = microphone_gate::<std::io::Error>(Ok(false), || {
            asked += 1;
            Ok(())
        });
        assert!(
            matches!(gate, Err(AudioDeviceError::PermissionDenied)),
            "{gate:?}"
        );
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_question_that_cannot_be_put_still_says_not_allowed() {
        let gate = microphone_gate(Ok(false), || Err(std::io::Error::other("no activity")));
        assert!(
            matches!(gate, Err(AudioDeviceError::PermissionDenied)),
            "{gate:?}"
        );
    }

    #[test]
    fn a_check_that_fails_is_not_reported_as_a_refusal() {
        let gate = microphone_gate(Err(std::io::Error::other("no activity")), || Ok(()));
        assert!(
            matches!(gate, Err(AudioDeviceError::Backend { .. })),
            "{gate:?}"
        );
    }

    #[test]
    fn a_synthetic_microphone_refuses_to_open_without_a_file() {
        // The test environment must not have the file switch set, or the refusal is not what
        // is being exercised.
        if photon_media::fake_mic::requested().is_some() {
            return;
        }
        let audio = CallAudio::synthetic();
        let sink: AudioFrameSink = std::sync::Arc::new(|_| {});
        let result = futures_executor_block(audio.start_capture(None, sink));
        assert!(
            matches!(result, Err(AudioDeviceError::Backend { .. })),
            "expected a refusal, got {result:?}"
        );
    }

    #[test]
    fn a_synthetic_microphone_lists_no_real_device() {
        let audio = CallAudio::synthetic();
        let inputs = futures_executor_block(audio.list_inputs());
        assert!(matches!(inputs, Ok(ref devices) if devices.is_empty()));
    }

    #[cfg(feature = "test-control")]
    #[test]
    fn the_synthetic_picture_moves() {
        let a = synthetic::frame(0, 0);
        let b = synthetic::frame(8, 0);
        assert_eq!(a.data.len(), 320 * 240 * 4);
        assert_ne!(a.data, b.data);
    }

    #[cfg(feature = "test-control")]
    #[test]
    fn the_synthetic_camera_delivers_frames_until_stopped() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let seen = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = std::sync::Arc::clone(&seen);
        let sink: VideoFrameSink = std::sync::Arc::new(move |_| {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        let handle = synthetic::start(sink);
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert!(handle.stop().is_ok());
        assert!(seen.load(Ordering::Relaxed) >= 2);
    }

    /// Poll a future that completes without waiting on anything.
    #[allow(clippy::panic)] // a test helper: a pending future is a broken test
    fn futures_executor_block<T>(future: BoxFuture<'_, T>) -> T {
        use std::task::{Context, Poll, Waker};
        let mut future = future;
        let mut context = Context::from_waker(Waker::noop());
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the future was expected to be ready at once"),
        }
    }
}
