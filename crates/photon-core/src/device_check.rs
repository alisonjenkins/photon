//! The check of microphone, camera and speaker before joining a call (spec 021 T014).
//!
//! One task opens and closes the devices, in the order it is asked, so a device is let go of
//! before it is opened again and before the call that follows opens it. The GUI sees what was
//! asked at once and how it went when the device answers. With the check closed the task
//! holds nothing and waits.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use futures_channel::mpsc::{self, UnboundedSender};
use futures_channel::oneshot;
use photon_api::calls::DeviceKind;
use photon_api::device_check::{CheckedDevice, DeviceCheckVm, preview};
use photon_api::frames::FrameSink;
use photon_api::ringing::CallKind;
use photon_api::{Observable, RoomId};
use photon_platform::{BoxFuture, FrameSlot};

use crate::call::frames::show_frame;
use crate::calls::CallShared;
use crate::request_ui_wake;
use crate::settings::sections::calls::CallsPage;

#[cfg(not(target_arch = "wasm32"))]
mod devices;
#[cfg(target_arch = "wasm32")]
#[path = "device_check/no_devices.rs"]
mod devices;

pub use devices::CheckDevices;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use devices::{Meter, camera_picture, microphone_error_message};

/// What a call starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStart {
    /// User id -> volume percent, for the people not at full volume.
    pub volumes: Vec<(String, u16)>,
    /// `None` is the system default.
    pub microphone: Option<String>,
    pub microphone_on: bool,
    /// `None` is the system default.
    pub camera: Option<String>,
    pub camera_on: bool,
    /// What the call is for, which the call's membership says too.
    pub kind: CallKind,
}

impl Default for CallStart {
    fn default() -> Self {
        Self {
            volumes: Vec::new(),
            microphone: None,
            microphone_on: true,
            camera: None,
            camera_on: true,
            kind: CallKind::Video,
        }
    }
}

impl CallStart {
    /// The `m.call.intent` of the call's membership.
    #[must_use]
    pub const fn intent(&self) -> &'static str {
        match self.kind {
            CallKind::Voice => "audio",
            CallKind::Video => "video",
        }
    }
}

/// What the device task is asked, in order.
enum Ask {
    /// Look the devices up, and open these two; a picked one that is away gives way to the
    /// system default. One that is not to be on is only looked up.
    Open {
        microphone: Option<String>,
        camera: Option<String>,
        microphone_on: bool,
        camera_on: bool,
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

    /// The devices of the check, which a voice message is recorded with too.
    pub(crate) fn devices(&self) -> Option<&CheckDevices> {
        self.devices.get()
    }

    /// The microphone chosen for calls; `None` is the system's.
    pub(crate) fn microphone(&self) -> Option<String> {
        self.page.kept_devices().microphone
    }

    /// The devices chosen for calls.
    pub(crate) fn chosen(&self) -> CallStart {
        self.page.kept_devices()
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
    pub(crate) fn open(self: &Arc<Self>, room: &RoomId, kind: CallKind) -> bool {
        let Some(devices) = self.devices.get() else {
            return false;
        };
        if !self.page.checks_devices() {
            tracing::debug!(%room, "joining at once: the user skips the device check");
            return false;
        }
        let start = self.page.kept_devices();
        let microphone_on = start.microphone_on;
        let camera_on = kind == CallKind::Video && start.camera_on;
        let state = |on| {
            if on {
                CheckedDevice::Starting
            } else {
                CheckedDevice::Off
            }
        };
        let publishing = self
            .publishing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.vm.publish(Some(DeviceCheckVm {
            room: room.clone(),
            kind,
            microphones: Arc::default(),
            microphone: start.microphone.as_deref().map(Into::into),
            microphone_state: state(microphone_on),
            level: 0,
            cameras: Arc::default(),
            camera: start.camera.as_deref().map(Into::into),
            camera_state: state(camera_on),
        }));
        drop(publishing);
        tracing::info!(%room, "device check opened");
        self.ask(
            devices,
            Ask::Open {
                microphone: start.microphone,
                camera: start.camera,
                microphone_on,
                camera_on,
            },
        );
        true
    }

    /// Give `ask` to the device task, starting it if there is none.
    fn ask(self: &Arc<Self>, devices: &CheckDevices, ask: Ask) {
        let mut task = self.task.lock().unwrap_or_else(PoisonError::into_inner);
        let asks = task.get_or_insert_with(|| {
            let (asks, received) = mpsc::unbounded();
            self.calls.spawn(Box::pin(devices::hold_devices(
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
    /// go of, which the call waits for. A voice call is one until its camera is turned on.
    pub(crate) fn finish(
        self: &Arc<Self>,
        room: &RoomId,
        kind: CallKind,
    ) -> (CallStart, BoxFuture<'static, ()>) {
        let kept = self.page.kept_devices();
        let kept = CallStart {
            camera_on: kind == CallKind::Video && kept.camera_on,
            kind,
            ..kept
        };
        let start = match self.vm.snapshot().as_ref() {
            Some(open) if open.room == *room => CallStart {
                microphone_on: open.microphone_state.wanted(),
                camera_on: open.camera_state.wanted(),
                kind: if open.camera_state.wanted() {
                    CallKind::Video
                } else {
                    kind
                },
                ..kept
            },
            _ => kept,
        };
        (start, self.close())
    }

    /// Turn the microphone or the camera on or off, now and at the start of calls from here
    /// on. A camera turned on in a voice call is for that call alone.
    pub(crate) fn turn(self: &Arc<Self>, kind: DeviceKind, on: bool) {
        let mut asked = None;
        let mut keep = false;
        self.update(|vm| {
            keep = kind == DeviceKind::Microphone || vm.kind == CallKind::Video;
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
            if keep && let Err(error) = self.page.keep_on(kind, on) {
                tracing::warn!(%error, ?kind, "on or off holds until the next start only");
            }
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
