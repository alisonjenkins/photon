//! The task that holds the check's microphone and camera.

use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Instant;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;
use photon_api::calls::CallDevice;
use photon_api::device_check::CheckedDevice;
use photon_api::strings::MessageId;
use photon_platform::FrameSlot;
use photon_platform::call_encode::CallEncoders;
use photon_platform::capture::{AudioFrameSink, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{AudioDeviceError, AudioDevices, CameraBackend};
use photon_types::{AudioFrame, MediaDevice, VideoPicture};

use super::{Ask, DeviceCheck, Pick};
use crate::call::controls::{camera_error_message, error_chain};
use crate::call::media_pipeline::DropOldest;
use crate::camera_effect::{CameraEffectControl, CameraEffectRunner};

/// The devices the check opens: those a call would.
#[derive(Clone)]
pub struct CheckDevices {
    pub audio: Arc<dyn AudioDevices>,
    pub camera: Arc<dyn CameraBackend>,
    /// Turns a camera's JPEG into a picture that can be shown.
    pub encoders: Arc<dyn CallEncoders>,
}

impl std::fmt::Debug for CheckDevices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CheckDevices").finish_non_exhaustive()
    }
}

/// Runs the check's devices as asked, until the core goes.
pub(super) async fn hold_devices(
    check: Weak<DeviceCheck>,
    devices: CheckDevices,
    effects: Arc<CameraEffectControl>,
    mut asks: UnboundedReceiver<Ask>,
) {
    let mut microphone: Option<CaptureHandle> = None;
    let mut camera: Option<Preview> = None;
    while let Some(ask) = asks.next().await {
        match ask {
            Ask::Open {
                microphone: asked_mic,
                camera: asked_camera,
                microphone_on,
                camera_on,
            } => {
                let (asked_mic, asked_camera) =
                    list(&check, &devices, asked_mic, asked_camera).await;
                drop(microphone.take());
                if microphone_on {
                    microphone = open_microphone(&check, &devices, asked_mic).await;
                }
                drop(camera.take());
                if camera_on {
                    camera = open_camera(&check, &devices, &effects, asked_camera).await;
                }
            }
            Ask::Microphone(pick) => {
                drop(microphone.take());
                if let Some(Pick(device)) = pick {
                    microphone = open_microphone(&check, &devices, device).await;
                }
            }
            Ask::Camera(pick) => {
                drop(camera.take());
                if let Some(Pick(device)) = pick {
                    camera = open_camera(&check, &devices, &effects, device).await;
                }
            }
            Ask::Close(closed) => {
                drop(microphone.take());
                drop(camera.take());
                tracing::debug!("device check let go of its devices");
                // Nobody waits when the check was closed without a call.
                let _ = closed.send(());
            }
        }
    }
}

/// List the devices, and say which of the two picked ones are there to open.
async fn list(
    check: &Weak<DeviceCheck>,
    devices: &CheckDevices,
    microphone: Option<String>,
    camera: Option<String>,
) -> (Option<String>, Option<String>) {
    let microphones = devices.audio.list_inputs().await.unwrap_or_else(|error| {
        tracing::warn!(error = %error_chain(&error), "listing microphones failed");
        Vec::new()
    });
    let cameras = devices.camera.list().await.unwrap_or_else(|error| {
        tracing::warn!(error = %error_chain(&error), "listing cameras failed");
        Vec::new()
    });
    let there = |picked: Option<String>, found: &[MediaDevice]| {
        picked.filter(|id| found.iter().any(|device| device.id == *id))
    };
    let (microphone, camera) = (there(microphone, &microphones), there(camera, &cameras));
    if let Some(check) = check.upgrade() {
        check.update(|vm| {
            vm.microphones = listed(&microphones);
            vm.cameras = listed(&cameras);
            // Shown as what is opened: the default, for one that is away.
            vm.microphone = microphone.as_deref().map(Into::into);
            vm.camera = camera.as_deref().map(Into::into);
        });
    }
    (microphone, camera)
}

fn listed(devices: &[MediaDevice]) -> Arc<[CallDevice]> {
    devices
        .iter()
        .map(|device| CallDevice {
            id: device.id.as_str().into(),
            label: device.label.as_str().into(),
        })
        .collect()
}

/// How opening a device went, for the view model. A device turned off meanwhile stays off.
fn settle(state: &mut CheckedDevice, problem: Option<MessageId>) {
    if *state == CheckedDevice::Starting {
        *state = problem.map_or(CheckedDevice::On, CheckedDevice::Failed);
    }
}

async fn open_microphone(
    check: &Weak<DeviceCheck>,
    devices: &CheckDevices,
    device: Option<String>,
) -> Option<CaptureHandle> {
    let (heard, meter) = (Weak::clone(check), Mutex::new(Meter::default()));
    let sink: AudioFrameSink = Arc::new(move |frame: AudioFrame| {
        let level = meter
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hear(&frame);
        if let Some(level) = level
            && let Some(check) = heard.upgrade()
        {
            check.update(|vm| {
                if vm.microphone_state.wanted() {
                    vm.level = level;
                }
            });
        }
    });
    let opened = devices.audio.start_capture(device, sink).await;
    let problem = opened.as_ref().err().map(|error| {
        tracing::warn!(error = %error_chain(error), "device check: the microphone did not open");
        microphone_error_message(error)
    });
    if let Some(check) = check.upgrade() {
        check.update(|vm| settle(&mut vm.microphone_state, problem));
    }
    opened.ok()
}

/// What to tell the person about a microphone that did not start.
pub const fn microphone_error_message(error: &AudioDeviceError) -> MessageId {
    match error {
        AudioDeviceError::PermissionDenied => MessageId::MicrophoneNotAllowed,
        AudioDeviceError::NotFound { .. } => MessageId::MicrophoneNotFound,
        AudioDeviceError::Busy { .. } => MessageId::MicrophoneInUse,
        AudioDeviceError::Unsupported { .. } => MessageId::MicrophoneUnsupported,
        AudioDeviceError::Backend { .. } => MessageId::MicrophoneDidNotStart,
    }
}

async fn open_camera(
    check: &Weak<DeviceCheck>,
    devices: &CheckDevices,
    effects: &Arc<CameraEffectControl>,
    device: Option<String>,
) -> Option<Preview> {
    let slot = check.upgrade()?.slot.clone();
    let opened = Preview::start(devices, effects, device, slot).await;
    let problem = opened.as_ref().err().copied();
    if let Some(check) = check.upgrade() {
        check.update(|vm| settle(&mut vm.camera_state, problem));
    }
    opened.ok()
}

/// A running camera and the thread that turns its pictures into what the call would send:
/// decoded, with the background effect in place. It keeps only the newest picture.
struct Preview {
    capture: Option<CaptureHandle>,
    pictures: Arc<DropOldest<VideoPicture>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Preview {
    async fn start(
        devices: &CheckDevices,
        effects: &Arc<CameraEffectControl>,
        device: Option<String>,
        slot: FrameSlot,
    ) -> Result<Self, MessageId> {
        let pictures = Arc::new(DropOldest::new(1));
        let queue = Arc::clone(&pictures);
        let sink: VideoFrameSink = Arc::new(move |picture| {
            queue.push(picture);
        });
        let capture = devices.camera.start(device, sink).await.map_err(|error| {
            tracing::warn!(error = %error_chain(&error), "device check: the camera did not open");
            camera_error_message(&error)
        })?;
        let queue = Arc::clone(&pictures);
        let encoders = Arc::clone(&devices.encoders);
        let mut effect = CameraEffectRunner::new(Arc::clone(effects));
        let worker = std::thread::Builder::new()
            .name("camera-check".to_owned())
            .spawn(move || {
                while let Some(picture) = queue.pop() {
                    if let Some(picture) = camera_picture(&*encoders, &mut effect, picture) {
                        slot.put(picture);
                    }
                }
            })
            .map_err(|error| {
                tracing::error!(%error, "device check: no thread for the camera's picture");
                MessageId::CameraDidNotStart
            })?;
        Ok(Self {
            capture: Some(capture),
            pictures,
            worker: Some(worker),
        })
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        drop(self.capture.take());
        self.pictures.close();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::error!("the camera check's thread panicked");
        }
    }
}

/// `picture` as the call would send it; `None` for a JPEG that is corrupt.
pub fn camera_picture(
    encoders: &dyn CallEncoders,
    effect: &mut CameraEffectRunner,
    picture: VideoPicture,
) -> Option<VideoPicture> {
    let picture = match picture {
        VideoPicture::Mjpeg(jpeg) => VideoPicture::I420(encoders.decode_mjpeg(&jpeg)?),
        other => other,
    };
    if !effect.refresh() {
        return Some(picture);
    }
    let mut pixels = match picture {
        VideoPicture::I420(pixels) => pixels,
        VideoPicture::Rgba(rgba) => encoders.rgba_to_i420(rgba.width, rgba.height, &rgba.data),
        VideoPicture::Mjpeg(_) => return None,
    };
    effect.apply(&mut pixels, Instant::now());
    Some(VideoPicture::I420(pixels))
}

/// How many times a second the level is shown.
const LEVELS_PER_SECOND: u32 = 15;
/// The quietest sound that moves the meter, in dB below full scale.
const QUIETEST_DB: f32 = 60.0;
/// The level moves in steps this large, so that a steady hum is not a change.
const STEP: u8 = 4;

/// The loudest sample of each fifteenth of a second, on a decibel scale from 0 to 100.
#[derive(Debug, Default)]
pub struct Meter {
    peak: f32,
    heard: usize,
}

impl Meter {
    /// Take `frame` in; the level when it is due.
    pub fn hear(&mut self, frame: &AudioFrame) -> Option<u8> {
        self.peak = frame
            .data
            .iter()
            .fold(self.peak, |peak, sample| peak.max(sample.abs()));
        self.heard = self.heard.saturating_add(frame.data.len());
        let a_second = frame.sample_rate.saturating_mul(u32::from(frame.channels));
        let due = usize::try_from(a_second / LEVELS_PER_SECOND).unwrap_or(usize::MAX);
        if self.heard < due {
            return None;
        }
        self.heard = 0;
        Some(level_of(std::mem::take(&mut self.peak)))
    }
}

/// The level for a peak between 0 and 1.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held between 0 and 100 first"
)]
fn level_of(peak: f32) -> u8 {
    let above = 20.0f32.mul_add(peak.max(f32::MIN_POSITIVE).log10(), QUIETEST_DB);
    let level = (above / QUIETEST_DB * 100.0).clamp(0.0, 100.0) as u8;
    level.next_multiple_of(STEP).min(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(sample: f32, samples: usize) -> AudioFrame {
        AudioFrame {
            sample_rate: 48_000,
            channels: 1,
            data: vec![sample; samples],
            timestamp_us: 0,
        }
    }

    #[test]
    fn the_level_goes_from_silence_to_full_scale_in_decibels() {
        assert_eq!(level_of(0.0), 0);
        assert_eq!(level_of(0.001), 0, "60 dB down is as good as silent");
        assert_eq!(level_of(0.031_7), 52, "30 dB down is half way");
        assert_eq!(level_of(1.0), 100);
        assert_eq!(level_of(3.0), 100, "clipping does not pass the end");
    }

    #[test]
    fn a_level_comes_fifteen_times_a_second_and_is_the_loudest_since_the_last() {
        let mut meter = Meter::default();
        assert_eq!(meter.hear(&frame(-1.0, 960)), None);
        assert_eq!(meter.hear(&frame(0.0, 960)), None);
        assert_eq!(meter.hear(&frame(0.0, 960)), None);
        assert_eq!(meter.hear(&frame(0.0, 960)), Some(100));
        assert_eq!(meter.hear(&frame(0.0, 3_200)), Some(0));
    }
}
