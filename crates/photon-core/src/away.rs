//! Turns this user's camera off while a phone shows another app or is locked.

use std::sync::{Mutex, PoisonError};

use crate::call::controls::CallControlRequest;
use crate::calls::CallShared;

/// The room of the call whose camera went off because Photon left the front of the screen.
/// The system takes the camera away then, and the others would be left with a frozen picture.
#[derive(Debug, Default)]
pub struct AwayCamera(Mutex<Option<String>>);

impl AwayCamera {
    /// Photon is in front of the user again, or no longer. The camera comes back only if this
    /// turned it off, and only in the call it was on in.
    pub fn set_in_front(&self, calls: &CallShared, in_front: bool) {
        let (_, detail) = calls.detail();
        let room = detail.call.room_id;
        let mut off_in = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if in_front {
            let back = off_in.take().is_some_and(|off_in| room == Some(off_in));
            drop(off_in);
            if back {
                calls.send(CallControlRequest::SetCameraOn(true));
            }
        } else if detail.controls.camera_live && off_in.is_none() {
            *off_in = room;
            drop(off_in);
            calls.send(CallControlRequest::SetCameraOn(false));
        }
    }
}
