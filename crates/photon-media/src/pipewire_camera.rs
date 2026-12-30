//! The cameras `PipeWire` offers, as the app's camera back end.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use photon_platform::{BoxFuture, CaptureHandle, VideoFrameSink};
use photon_types::{MediaDevice, MediaDeviceKind};

use crate::device_enumeration::{PUMP_LOOK, PumpEnd, pump, stop_thread};
use crate::device_holders::{DeviceHolder, holders_of};
use crate::pipewire_capture::{
    CaptureRequest, DEFAULT_CAPTURE_FPS, DEFAULT_CAPTURE_SIZE, PipewireCapturer, SourceProfile,
};
use crate::pipewire_nodes::{
    PipewireError, PipewireVideoSource, list_video_sources, offered_video_sizes,
};

/// How long a camera thread may take to open its node before the start is reported as failed.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Cameras through `PipeWire`, which owns the device nodes on a desktop.
///
/// Stateless: each call asks `PipeWire` afresh. A capture opens its node directly rather than
/// falling back to `V4L2`, so a failure reaches the caller as the error it was.
#[derive(Debug, Default, Clone, Copy)]
pub struct PipewireCameraBackend;

impl photon_platform::CameraBackend for PipewireCameraBackend {
    fn capabilities(&self) -> photon_platform::CameraCaps {
        // Whether `PipeWire` is reachable is only known when it is asked: `list` reports it.
        photon_platform::CameraCaps { available: true }
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, photon_platform::CameraError>> {
        Box::pin(async move {
            list_video_sources()
                .map(|sources| camera_devices_from_sources(&sources))
                .map_err(|source| photon_platform::CameraError::Backend {
                    source: Box::new(source),
                })
        })
    }

    fn start(
        &self,
        device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, photon_platform::CameraError>> {
        Box::pin(async move {
            let label = device_id.clone().unwrap_or_else(|| "default".to_owned());
            let sources = list_video_sources()
                .map_err(|source| camera_error_from_pipewire(&label, source, &[]))?;
            let node_id = resolve_camera_node(&sources, device_id.as_deref())?;
            start_camera_thread(camera_candidates(&sources, node_id), label, sink)
        })
    }
}

/// `chosen` first, then every other source as a fallback.
///
/// A camera can be listed and still refuse every format we can ask for, which shows only
/// once the stream negotiates. Falling through to the next source gives a working call
/// instead of none; the substitution is logged where it happens.
#[must_use]
pub fn camera_candidates(sources: &[PipewireVideoSource], chosen: u32) -> Vec<u32> {
    std::iter::once(chosen)
        .chain(
            sources
                .iter()
                .map(|source| source.node_id)
                .filter(|&node_id| node_id != chosen),
        )
        .collect()
}

/// Wait for `capturer`'s first frame, or `None` once it fails, `stop` is set, or `timeout`
/// passes.
fn first_frame(
    capturer: &PipewireCapturer,
    stop: &AtomicBool,
    timeout: Duration,
) -> Option<crate::captured_frame::CapturedFrame> {
    let deadline = std::time::Instant::now().checked_add(timeout)?;
    while std::time::Instant::now() < deadline && !stop.load(Ordering::Relaxed) {
        if let Some(frame) = capturer.try_recv() {
            return Some(frame);
        }
        if capturer.failed() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

/// The size to ask camera `node_id` for: the default, unless the node cannot produce it.
fn camera_size_for(node_id: u32) -> libspa::utils::Rectangle {
    match offered_video_sizes(node_id) {
        Ok(offer) => {
            let size = offer.size_to_ask_for(DEFAULT_CAPTURE_SIZE);
            if size != DEFAULT_CAPTURE_SIZE {
                tracing::info!(
                    node_id,
                    width = size.width,
                    height = size.height,
                    "camera does not offer the default size; asking for one it does"
                );
            }
            size
        }
        Err(error) => {
            tracing::warn!(node_id, %error, "could not read the camera's sizes; asking for the default");
            DEFAULT_CAPTURE_SIZE
        }
    }
}

/// Open the first of `candidates` that delivers a frame, on its own thread, and pump its
/// frames into `sink` until the handle stops.
///
/// A frame, not an open stream: a stream opens before it negotiates, and a format the
/// device rejects fails only after that. The thread owns the capturer, so nothing about it
/// has to be `Send`.
fn start_camera_thread(
    candidates: Vec<u32>,
    label: String,
    sink: VideoFrameSink,
) -> Result<CaptureHandle, photon_platform::CameraError> {
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), photon_platform::CameraError>>();
    let thread_stop = Arc::clone(&stop);
    // Each candidate may take a start timeout to open and another to deliver its first frame.
    let ready_timeout = START_TIMEOUT
        .saturating_mul(2)
        .saturating_mul(u32::try_from(candidates.len()).unwrap_or(u32::MAX))
        .max(START_TIMEOUT);
    let chosen = candidates.first().copied();
    let pump = std::thread::Builder::new()
        .name("camera-platform-capture".to_owned())
        .spawn(move || {
            let mut last_error = None;
            let mut started = None;
            for node_id in candidates {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                // MJPEG is handed over undecoded: a GPU that decodes JPEG can take it from
                // there to the encoder without it ever being pixels in ordinary memory, and
                // the call decodes it on the CPU only when it cannot (see
                // `CapturedFrame::into_picture`).
                let target_size = camera_size_for(node_id);
                let capturer = match PipewireCapturer::start_with(
                    node_id,
                    CaptureRequest {
                        target_fps: DEFAULT_CAPTURE_FPS,
                        target_size,
                        target: photon_codec::EncodeTarget::software(),
                        profile: SourceProfile::Camera,
                        deliver_mjpeg: true,
                        max_useful_size: None,
                    },
                ) {
                    Ok(capturer) => capturer,
                    Err(error) => {
                        tracing::warn!(node_id, %error, "camera failed to open; trying the next");
                        // Only now is the holder worth looking up: it is read on failure alone.
                        let holders = holders_of("/dev/video");
                        last_error = Some(camera_error_from_pipewire(&label, error, &holders));
                        continue;
                    }
                };
                if let Some(frame) = first_frame(&capturer, &thread_stop, START_TIMEOUT) {
                    if Some(node_id) != chosen {
                        tracing::warn!(
                            chosen_node = chosen,
                            node_id,
                            "the chosen camera delivered no frames; using another"
                        );
                    }
                    started = Some((node_id, capturer, frame));
                    break;
                }
                let (width, height) = capturer.size();
                tracing::warn!(
                    node_id,
                    width,
                    height,
                    "camera stream failed before its first frame; trying the next"
                );
                capturer.stop();
                last_error = Some(photon_platform::CameraError::Backend {
                    source: Box::new(std::io::Error::other(format!(
                        "camera node {node_id} delivered no frames"
                    ))),
                });
            }
            let Some((node_id, capturer, frame)) = started else {
                let _ = ready_tx.send(Err(last_error.unwrap_or_else(|| {
                    photon_platform::CameraError::NotFound {
                        device_id: label.clone(),
                    }
                })));
                return;
            };
            let _ = ready_tx.send(Ok(()));
            (*sink)(frame.into_picture());
            let end = pump(
                &thread_stop,
                || capturer.recv_timeout(PUMP_LOOK),
                || capturer.failed(),
                |frame| (*sink)(frame.into_picture()),
            );
            if end == PumpEnd::Failed {
                tracing::warn!(node_id, "camera stream failed; capture is stopping");
            }
        })
        .map_err(|source| photon_platform::CameraError::Backend {
            source: Box::new(source),
        })?;

    match ready_rx.recv_timeout(ready_timeout) {
        Ok(Ok(())) => Ok(CaptureHandle::new(move || stop_thread(&stop, pump))),
        Ok(Err(error)) => {
            let _ = pump.join();
            Err(error)
        }
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err(photon_platform::CameraError::Backend {
                source: Box::new(std::io::Error::other("camera did not start in time")),
            })
        }
    }
}

/// In front of a node's name in a camera id.
const NAMED_NODE: &str = "video-input-pw-name-";
/// In front of a node's number in a camera id.
const NUMBERED_NODE: &str = "video-input-pw-";

/// The id a call opens `source` by.
///
/// It is built from the node's name, because a picked camera is kept between runs and
/// `PipeWire` numbers its nodes afresh each time it starts: a kept number could later name
/// another camera. A node that shares its name, or has none, can only go by its number.
fn camera_id(sources: &[PipewireVideoSource], source: &PipewireVideoSource) -> String {
    let same_name = sources.iter().filter(|other| other.name == source.name);
    if source.name.is_empty() || same_name.count() > 1 {
        format!("{NUMBERED_NODE}{}", source.node_id)
    } else {
        format!("{NAMED_NODE}{}", source.name)
    }
}

/// The cameras `PipeWire` offers, with ids that [`resolve_camera_node`] finds them by, in
/// this run and in later ones.
#[must_use]
pub fn camera_devices_from_sources(sources: &[PipewireVideoSource]) -> Vec<MediaDevice> {
    sources
        .iter()
        .map(|source| MediaDevice {
            id: camera_id(sources, source),
            label: source.description.clone(),
            kind: MediaDeviceKind::VideoInput,
        })
        .collect()
}

/// The `PipeWire` node a camera id names, if that node is one of `sources`.
///
/// `None` names the default camera, which is the first source listed. The id of a
/// `V4L2`-only camera (`video-input-{index}`) names nothing `PipeWire` can open, so it does
/// not resolve here.
///
/// # Errors
///
/// [`photon_platform::CameraError::NotFound`] when the id names no listed source, or when
/// `device_id` is `None` and `sources` is empty.
pub fn resolve_camera_node(
    sources: &[PipewireVideoSource],
    device_id: Option<&str>,
) -> Result<u32, photon_platform::CameraError> {
    sources
        .iter()
        .find(|source| device_id.is_none_or(|id| camera_id(sources, source) == id))
        .map(|source| source.node_id)
        .ok_or_else(|| photon_platform::CameraError::NotFound {
            device_id: device_id.unwrap_or("default").to_owned(),
        })
}

/// Classify a camera that failed to start from `PipeWire`.
///
/// Only a failure while setting up the stream can mean the camera is busy, so only that one
/// becomes [`photon_platform::CameraError::Busy`], and only when `holders` names a process
/// holding the device. Every other failure keeps its source as
/// [`photon_platform::CameraError::Backend`]. No `PipeWire` error carries an errno, so
/// `PermissionDenied` and `NotFound` cannot come from here.
#[must_use]
pub fn camera_error_from_pipewire(
    device_id: &str,
    err: PipewireError,
    holders: &[DeviceHolder],
) -> photon_platform::CameraError {
    match err {
        PipewireError::StreamSetup { .. } if !holders.is_empty() => {
            photon_platform::CameraError::Busy {
                device_id: device_id.to_owned(),
            }
        }
        other => photon_platform::CameraError::Backend {
            source: Box::new(other),
        },
    }
}
