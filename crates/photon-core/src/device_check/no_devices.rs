//! The browser opens its devices as the call starts, so nothing offers the check there; what is
//! asked anyway is answered without a device.

use std::sync::{Arc, Weak};

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;

use super::{Ask, DeviceCheck, Pick};
use crate::camera_effect::CameraEffectControl;

/// The devices the check opens: none in the browser.
#[derive(Debug, Clone)]
pub struct CheckDevices;

pub(super) async fn hold_devices(
    _check: Weak<DeviceCheck>,
    _devices: CheckDevices,
    _effects: Arc<CameraEffectControl>,
    mut asks: UnboundedReceiver<Ask>,
) {
    while let Some(ask) = asks.next().await {
        match ask {
            Ask::Open {
                microphone,
                camera,
                microphone_on,
                camera_on,
            } => {
                tracing::debug!(
                    ?microphone,
                    ?camera,
                    microphone_on,
                    camera_on,
                    "no device check in the browser"
                );
            }
            Ask::Microphone(pick) | Ask::Camera(pick) => {
                let device = pick.map(|Pick(device)| device);
                tracing::debug!(?device, "no device check in the browser");
            }
            Ask::Close(closed) => {
                // Nobody waits when the check was closed without a call.
                let _ = closed.send(());
            }
        }
    }
}
