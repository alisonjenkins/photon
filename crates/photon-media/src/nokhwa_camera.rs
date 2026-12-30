//! The operating system's own cameras, as the app's camera back end.
//!
//! Linux uses `PipeWire` instead, which can share a camera another program holds.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::RecvTimeoutError;

use photon_platform::{BoxFuture, CameraError, CaptureHandle, VideoFrameSink};
use photon_types::{MediaDevice, MediaDeviceKind};

use crate::camera::CameraCapturer;
use crate::captured_frame::CapturedFrame;
use crate::device_enumeration::{PUMP_LOOK, PumpEnd, pump, stop_thread};

const ID_PREFIX: &str = "video-input-";

/// The cameras `nokhwa` finds: Media Foundation's on Windows.
#[derive(Debug, Clone, Copy, Default)]
pub struct NokhwaCameraBackend;

impl photon_platform::CameraBackend for NokhwaCameraBackend {
    fn capabilities(&self) -> photon_platform::CameraCaps {
        photon_platform::CameraCaps { available: true }
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        Box::pin(async move {
            let cameras = nokhwa::query(nokhwa::utils::ApiBackend::Auto).map_err(backend)?;
            Ok(cameras
                .iter()
                .filter_map(|camera| {
                    let index = camera.index().as_index().ok()?;
                    Some(MediaDevice {
                        id: device_id(index),
                        label: camera.human_name(),
                        kind: MediaDeviceKind::VideoInput,
                    })
                })
                .collect())
        })
    }

    fn start(
        &self,
        device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        Box::pin(async move {
            let capturer = match device_id {
                None => CameraCapturer::start(None, None),
                Some(id) => {
                    let index = index_of(&id).ok_or(CameraError::NotFound { device_id: id })?;
                    CameraCapturer::start_with_index(index, None, None)
                }
            }
            .map_err(backend)?;
            deliver(capturer, sink)
        })
    }
}

fn deliver(capturer: CameraCapturer, sink: VideoFrameSink) -> Result<CaptureHandle, CameraError> {
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("camera".to_owned())
        .spawn(move || {
            let gone = Cell::new(false);
            let end = pump(
                &stopping,
                || match capturer.recv_timeout(PUMP_LOOK) {
                    Ok(frame) => Some(frame),
                    Err(error) => {
                        gone.set(error == RecvTimeoutError::Disconnected);
                        None
                    }
                },
                || gone.get(),
                |frame| (*sink)(CapturedFrame::Planar(frame).into_picture()),
            );
            capturer.stop();
            if end == PumpEnd::Failed {
                tracing::warn!("the camera stopped sending pictures");
            }
        })
        .map_err(backend)?;
    Ok(CaptureHandle::new(move || stop_thread(&stop, thread)))
}

fn device_id(index: u32) -> String {
    format!("{ID_PREFIX}{index}")
}

fn index_of(device_id: &str) -> Option<u32> {
    device_id.strip_prefix(ID_PREFIX)?.parse().ok()
}

fn backend(source: impl std::error::Error + Send + Sync + 'static) -> CameraError {
    CameraError::Backend {
        source: Box::new(source),
    }
}

#[cfg(test)]
mod tests {
    use super::{device_id, index_of};

    #[test]
    fn a_listed_camera_id_opens_the_same_camera() {
        assert_eq!(index_of(&device_id(3)), Some(3));
    }

    #[test]
    fn an_id_from_another_system_names_no_camera() {
        assert_eq!(index_of("pipewire:52"), None);
        assert_eq!(index_of("video-input-"), None);
    }
}
