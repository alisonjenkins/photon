//! The devices the check before a call opens: the ones the call then opens itself.

use std::sync::Arc;

use photon_core::CallShared;
use photon_core::device_check::CheckDevices;

use crate::camera_effects::NativeCameraEffects;
use crate::devices::{CallAudio, CallCamera};
use crate::native_encoders::NativeCallEncoders;

/// This machine's devices, with the camera's background effects of `calls` ready for the
/// preview.
#[must_use]
pub fn devices(calls: &CallShared) -> CheckDevices {
    calls
        .camera_effects()
        .set_backends(NativeCameraEffects::shared());
    CheckDevices {
        audio: Arc::new(CallAudio::from_env()),
        camera: Arc::new(CallCamera::from_env()),
        encoders: Arc::new(NativeCallEncoders),
    }
}
