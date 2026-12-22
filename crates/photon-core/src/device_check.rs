//! The check of microphone, camera and speaker before joining a call (spec 021 T014).
//!
//! One task opens and closes the devices, in the order it is asked, so a device is let go of
//! before it is opened again and before the call that follows opens it. The GUI sees what was
//! asked at once and how it went when the device answers. With the check closed the task
//! holds nothing and waits.

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Instant;

use futures_channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures_channel::oneshot;
use futures_util::StreamExt as _;
use photon_api::calls::{CallDevice, DeviceKind};
use photon_api::device_check::{CheckedDevice, DeviceCheckVm, preview};
use photon_api::frames::FrameSink;
use photon_api::strings::MessageId;
use photon_api::{Observable, RoomId};
use photon_platform::call_encode::CallEncoders;
use photon_platform::capture::{AudioFrameSink, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{AudioDeviceError, AudioDevices, CameraBackend};
use photon_platform::{BoxFuture, FrameSlot};
use photon_types::{AudioFrame, MediaDevice, VideoPicture};

use crate::call::controls::{camera_error_message, error_chain};
use crate::call::frames::show_frame;
use crate::call::media_pipeline::DropOldest;
use crate::calls::CallShared;
use crate::camera_effect::{CameraEffectControl, CameraEffectRunner};
use crate::request_ui_wake;
use crate::settings::sections::calls::CallsPage;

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

/// What a call starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStart {
    /// `None` is the system default.
    pub microphone: Option<String>,
    pub microphone_on: bool,
    /// `None` is the system default.
    pub camera: Option<String>,
    pub camera_on: bool,
}

impl Default for CallStart {
    fn default() -> Self {
        Self {
            microphone: None,
            microphone_on: true,
            camera: None,
            camera_on: true,
        }
    }
}

/// What the device task is asked, in order.
enum Ask {
    /// Look the devices up, and open these two; a picked one that is away gives way to the
    /// system default.
    Open {
        microphone: Option<String>,
        camera: Option<String>,
    },
    /// Close the microphone, and open this one if one is given.
    Microphone(Option<Pick>),
    /// Close the camera, and open this one if one is given.
    Camera(Option<Pick>),
    /// Close both, then answer.
    Close(oneshot::Sender<()>),
}

/// A device to open; `None` inside is the system default.
struct Pick(Option<String>);

/// The check, and the task that holds its devices.
pub struct DeviceCheck {
    vm: Observable<Option<DeviceCheckVm>>,
    /// Held from reading the view model to publishing the next one.
    publishing: Mutex<()>,
    page: Arc<CallsPage>,
    calls: Arc<CallShared>,
    /// Set once by the frontend; until then there is no check.
    devices: OnceLock<CheckDevices>,
    /// The device task, from the first check on.
    task: Mutex<Option<UnboundedSender<Ask>>>,
    /// The camera's newest picture.
    slot: FrameSlot,
    /// Whether the GUI holds a picture of the camera.
    drawn: Mutex<bool>,
}

impl std::fmt::Debug for DeviceCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCheck")
            .field("offered", &self.devices.get().is_some())
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl DeviceCheck {
    pub(crate) fn new(page: Arc<CallsPage>, calls: Arc<CallShared>) -> Self {
        let slot = FrameSlot::default();
        slot.share_frames();
        // The effects and the decoder give pixels; nothing here makes a GPU frame.
        slot.refuse_gpu_frames();
        Self {
            vm: Observable::new(None, request_ui_wake),
            publishing: Mutex::new(()),
            page,
            calls,
            devices: OnceLock::new(),
            task: Mutex::new(None),
            slot,
            drawn: Mutex::new(false),
        }
    }

    /// Offer the check over `devices`. The first ones stay.
    pub fn use_devices(&self, devices: CheckDevices) {
        if self.devices.set(devices).is_err() {
            tracing::warn!("the device check was given devices twice; the first stay");
            return;
        }
        self.page.offer_device_check();
    }

    pub(crate) const fn vm(&self) -> &Observable<Option<DeviceCheckVm>> {
        &self.vm
    }

    /// Change the open check; nothing happens while it is closed.
    fn update(&self, change: impl FnOnce(&mut DeviceCheckVm)) {
        let publishing = self
            .publishing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let shown = self.vm.snapshot();
        if let Some(open) = shown.as_ref() {
            let mut next = open.clone();
            change(&mut next);
            if next != *open {
                self.vm.publish(Some(next));
            }
        }
        drop(publishing);
    }

    /// Open the check for `room`; false when there is none to open.
    pub(crate) fn open(self: &Arc<Self>, room: &RoomId) -> bool {
        let Some(devices) = self.devices.get() else {
            return false;
        };
        if !self.page.checks_devices() {
            tracing::debug!(%room, "joining at once: the user skips the device check");
            return false;
        }
        let start = self.page.kept_devices();
        let publishing = self
            .publishing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.vm.publish(Some(DeviceCheckVm {
            room: room.clone(),
            microphones: Arc::default(),
            microphone: start.microphone.as_deref().map(Into::into),
            microphone_state: CheckedDevice::Starting,
            level: 0,
            cameras: Arc::default(),
            camera: start.camera.as_deref().map(Into::into),
            camera_state: CheckedDevice::Starting,
        }));
        drop(publishing);
        tracing::info!(%room, "device check opened");
        self.ask(
            devices,
            Ask::Open {
                microphone: start.microphone,
                camera: start.camera,
            },
        );
        true
    }

    /// Give `ask` to the device task, starting it if there is none.
    fn ask(self: &Arc<Self>, devices: &CheckDevices, ask: Ask) {
        let mut task = self.task.lock().unwrap_or_else(PoisonError::into_inner);
        let asks = task.get_or_insert_with(|| {
            let (asks, received) = mpsc::unbounded();
            self.calls.spawn(Box::pin(hold_devices(
                Arc::downgrade(self),
                devices.clone(),
                Arc::clone(self.calls.camera_effects()),
                received,
            )));
            asks
        });
        if asks.unbounded_send(ask).is_err() {
            tracing::warn!("the device check's task is gone");
        }
        drop(task);
    }

    /// Ask the running device task; with none there is no device to act on.
    fn tell(self: &Arc<Self>, ask: Ask) {
        if let Some(devices) = self.devices.get() {
            self.ask(devices, ask);
        }
    }

    /// Close the check. Resolves once both devices were let go of.
    pub(crate) fn close(self: &Arc<Self>) -> BoxFuture<'static, ()> {
        let publishing = self
            .publishing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let was_open = self.vm.snapshot().is_some();
        if was_open {
            self.vm.publish(None);
        }
        drop(publishing);
        if !was_open {
            return Box::pin(std::future::ready(()));
        }
        tracing::info!("device check closed");
        let (closed, released) = oneshot::channel();
        self.tell(Ask::Close(closed));
        Box::pin(async move {
            // An error means the task is gone, and its devices with it.
            let _ = released.await;
        })
    }

    /// The call of `room` is about to start: what it starts with, and the check's devices let
    /// go of, which the call waits for.
    pub(crate) fn finish(self: &Arc<Self>, room: &RoomId) -> (CallStart, BoxFuture<'static, ()>) {
        let kept = self.page.kept_devices();
        let start = match self.vm.snapshot().as_ref() {
            Some(open) if open.room == *room => CallStart {
                microphone_on: open.microphone_state.wanted(),
                camera_on: open.camera_state.wanted(),
                ..kept
            },
            _ => kept,
        };
        (start, self.close())
    }

    /// Turn the microphone or the camera on or off.
    pub(crate) fn turn(self: &Arc<Self>, kind: DeviceKind, on: bool) {
        let mut asked = None;
        self.update(|vm| {
            let (state, device) = match kind {
                DeviceKind::Microphone => {
                    vm.level = 0;
                    (&mut vm.microphone_state, &vm.microphone)
                }
                DeviceKind::Camera => (&mut vm.camera_state, &vm.camera),
                DeviceKind::Speaker => return,
            };
            if state.wanted() == on {
                return;
            }
            *state = if on {
                CheckedDevice::Starting
            } else {
                CheckedDevice::Off
            };
            asked = Some(on.then(|| Pick(device.as_deref().map(str::to_owned))));
        });
        if let Some(pick) = asked {
            self.tell(match kind {
                DeviceKind::Camera => Ask::Camera(pick),
                DeviceKind::Microphone | DeviceKind::Speaker => Ask::Microphone(pick),
            });
        }
    }

    /// Use another microphone or camera, now and in calls from here on. One that is off stays
    /// off.
    pub(crate) fn choose(self: &Arc<Self>, kind: DeviceKind, device: Option<&Arc<str>>) {
        let mut open_it = None;
        self.update(|vm| {
            let (state, chosen) = match kind {
                DeviceKind::Microphone => {
                    vm.level = 0;
                    (&mut vm.microphone_state, &mut vm.microphone)
                }
                DeviceKind::Camera => (&mut vm.camera_state, &mut vm.camera),
                DeviceKind::Speaker => return,
            };
            *chosen = device.cloned();
            if state.wanted() {
                *state = CheckedDevice::Starting;
                open_it = Some(Pick(device.map(ToString::to_string)));
            }
        });
        if let Some(pick) = open_it {
            self.tell(match kind {
                DeviceKind::Camera => Ask::Camera(Some(pick)),
                DeviceKind::Microphone | DeviceKind::Speaker => Ask::Microphone(Some(pick)),
            });
        }
    }

    /// Lend the camera's newest picture to `sink`, and take the last one away once the camera
    /// is off or the check closed.
    pub(crate) fn show_frames(&self, sink: &mut impl FrameSink) {
        let seen = matches!(
            self.vm.snapshot().as_ref(),
            Some(open) if open.camera_state == CheckedDevice::On
        );
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(frame) = self.slot.take()
            && seen
        {
            match show_frame(sink, &preview(), &self.slot, frame) {
                Ok(()) => *drawn = true,
                Err(reason) => tracing::warn!(%reason, "dropped a camera preview"),
            }
        }
        if *drawn && !seen {
            sink.clear(&preview());
            *drawn = false;
        }
        drop(drawn);
    }
}

/// Runs the check's devices as asked, until the core goes.
async fn hold_devices(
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
            } => {
                let (asked_mic, asked_camera) =
                    list(&check, &devices, asked_mic, asked_camera).await;
                drop(microphone.take());
                microphone = open_microphone(&check, &devices, asked_mic).await;
                drop(camera.take());
                camera = open_camera(&check, &devices, &effects, asked_camera).await;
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
const fn microphone_error_message(error: &AudioDeviceError) -> MessageId {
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
                    if let Some(picture) = shown(&*encoders, &mut effect, picture) {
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
fn shown(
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
struct Meter {
    peak: f32,
    heard: usize,
}

impl Meter {
    /// Take `frame` in; the level when it is due.
    fn hear(&mut self, frame: &AudioFrame) -> Option<u8> {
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
