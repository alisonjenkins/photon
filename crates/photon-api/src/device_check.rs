//! Checking the microphone, camera and speaker before joining a call (spec 021 T014).
//!
//! While the check is open the core runs the microphone and the camera and shows what they
//! give: how loud the microphone is, and the picture on [`preview`]. What the user picks here
//! is what the call starts with. Closing the check, or joining, lets go of both devices.

use std::sync::Arc;

use crate::calls::{CallDevice, DeviceKind};
use crate::frames::{FrameTarget, VideoTrack};
use crate::ids::stand_ins;
use crate::ringing::CallKind;
use crate::strings::MessageId;
use crate::{Observable, RoomId};

/// Stands in for the user and device of [`preview`]; no Matrix user has this name.
const PREVIEW: &str = "device-check";

/// The tile the camera's picture is shown on while the check is open. Its frames come through
/// [`CallApi::show_frames`](crate::calls::CallApi::show_frames), like those of a call.
#[must_use]
pub fn preview() -> FrameTarget {
    let (user, device) = stand_ins(PREVIEW);
    FrameTarget {
        user,
        device,
        track: VideoTrack::Camera,
    }
}

/// Whether `target` is [`preview`], which is nobody's tile in a call.
#[must_use]
pub fn is_preview(target: &FrameTarget) -> bool {
    target.user.as_str() == PREVIEW
}

/// How one device does in the check.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CheckedDevice {
    /// Off: the call starts without it.
    Off,
    /// Being opened.
    #[default]
    Starting,
    On,
    /// It did not open; what to tell the person.
    Failed(MessageId),
}

impl CheckedDevice {
    /// Whether the call is to start with it. One that failed is tried again by the call.
    #[must_use]
    pub const fn wanted(self) -> bool {
        !matches!(self, Self::Off)
    }
}

/// The check while it is open.
///
/// The speakers and the picked one are in
/// [`CallVm::devices`](crate::calls::CallVm::devices), as the choice is not the call's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCheckVm {
    /// The room whose call is about to be joined.
    pub room: RoomId,
    /// The call that is about to be joined, to give to
    /// [`CallApi::join`](crate::calls::CallApi::join).
    pub kind: CallKind,
    pub microphones: Arc<[CallDevice]>,
    /// The picked microphone; `None` is the system default.
    pub microphone: Option<Arc<str>>,
    pub microphone_state: CheckedDevice,
    /// How loud the microphone is, from 0 to 100.
    pub level: u8,
    pub cameras: Arc<[CallDevice]>,
    /// The picked camera; `None` is the system default.
    pub camera: Option<Arc<str>>,
    pub camera_state: CheckedDevice,
}

/// What the core offers for checking the devices before a call.
///
/// Joining the room's call with [`CallApi::join`](crate::calls::CallApi::join) ends the check
/// and starts the call with what was picked.
pub trait DeviceCheckApi: Sized {
    /// The open check, or `None`.
    fn device_check(&self) -> &Observable<Option<DeviceCheckVm>>;

    /// Open the check for the call of `room`. False when there is nothing to show and the GUI
    /// joins at once: the user skips the check, or this platform has none. The camera starts
    /// off for a voice call.
    fn open_device_check(&self, room: &RoomId, kind: CallKind) -> bool;

    /// Close the check without joining.
    fn close_device_check(&self);

    /// Turn the microphone or the camera on or off, for the check and the call after it. A
    /// speaker is never off.
    fn turn_checked_device(&self, kind: DeviceKind, on: bool);

    /// Use another device, or the system default for `None`, in the check and in calls.
    fn choose_checked_device(&self, kind: DeviceKind, device: Option<Arc<str>>);

    /// Whether to join at once from now on, without a check. The calls settings page turns
    /// the check back on.
    fn skip_device_check(&self, skip: bool);
}
