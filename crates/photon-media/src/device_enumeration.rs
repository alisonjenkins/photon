use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait};
use photon_types::{AudioFrame, MediaDevice, MediaDeviceKind};

use crate::audio_capture::{AudioCapturer, CaptureError};
use crate::audio_playback::{AudioPlayer, AudioSink, PlaybackError};

/// What the host says of one audio device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Described {
    /// The host's own name for it, such as `alsa:hw:CARD=2,DEV=0`.
    pub id: Option<String>,
    /// The name people know it by.
    pub label: Option<String>,
}

impl Described {
    fn of(device: &cpal::Device) -> Self {
        Self {
            id: device.id().ok().map(|id| id.to_string()),
            label: device_label(device),
        }
    }
}

/// Turn one class of audio devices into the ids and labels the picker shows.
///
/// A picked id is kept between runs, so it holds both what the host calls the device and its
/// label. `ALSA` names some devices after the number of their card, and plugging something in or
/// out can hand that number to another card: with the label beside it, such an id names nothing
/// instead of naming the wrong microphone. Only a device the host has no name for falls back to
/// its position in `devices`, which is in enumeration order.
///
/// `kind` must be [`MediaDeviceKind::AudioInput`] or [`MediaDeviceKind::AudioOutput`]; any
/// other kind yields an empty list.
#[must_use]
pub fn audio_devices(kind: MediaDeviceKind, devices: &[Described]) -> Vec<MediaDevice> {
    let (prefix, fallback) = match kind {
        MediaDeviceKind::AudioInput => ("audio-input", "Microphone"),
        MediaDeviceKind::AudioOutput => ("audio-output", "Speaker"),
        MediaDeviceKind::VideoInput => return Vec::new(),
    };
    devices
        .iter()
        .enumerate()
        .map(|(i, device)| {
            let label = device
                .label
                .clone()
                .unwrap_or_else(|| format!("{fallback} {i}"));
            let id = device.id.as_ref().map_or_else(
                || format!("{prefix}-{i}|{label}"),
                |id| format!("{prefix}|{id}|{label}"),
            );
            MediaDevice { id, label, kind }
        })
        .collect()
}

/// The microphone [`list_audio_devices`] gave `id`, if it is there now.
pub(crate) fn find_microphone(host: &cpal::Host, id: &str) -> Option<cpal::Device> {
    let devices: Vec<cpal::Device> = host.input_devices().ok()?.collect();
    let described: Vec<Described> = devices.iter().map(Described::of).collect();
    let at = position_of(&described, id)?;
    devices.into_iter().nth(at)
}

/// Where in `microphones` the one with this `id` is.
fn position_of(microphones: &[Described], id: &str) -> Option<usize> {
    audio_devices(MediaDeviceKind::AudioInput, microphones)
        .iter()
        .position(|device| device.id == id)
}

/// The human-readable name of `device`, as the device picker and the logs show it.
///
/// cpal 0.18 dropped `Device::name()`; the name now comes from the device's description.
/// `None` when the backend cannot describe the device.
pub(crate) fn device_label(device: &cpal::Device) -> Option<String> {
    device
        .description()
        .ok()
        .map(|description| description.name().to_owned())
}

/// Get the default input device config (sample rate, channels).
#[must_use]
pub fn default_input_config() -> Option<(u32, u16)> {
    let host = crate::speakers::system_host();
    let device = host.default_input_device()?;
    let config = device.default_input_config().ok()?;
    Some((config.sample_rate(), config.channels()))
}

/// Get the default output device config.
#[must_use]
pub fn default_output_config() -> Option<(u32, u16)> {
    let host = crate::speakers::system_host();
    let device = host.default_output_device()?;
    let config = device.default_output_config().ok()?;
    Some((config.sample_rate(), config.channels()))
}

/// Every device of one audio direction, in enumeration order.
///
/// A failure of the host to enumerate is an error here, not an empty list: the trait reserves
/// "no devices" for a host that answered with none.
fn described(kind: MediaDeviceKind) -> Result<Vec<Described>, cpal::Error> {
    match kind {
        MediaDeviceKind::AudioInput => Ok(crate::speakers::system_host()
            .input_devices()?
            .map(|device| Described::of(&device))
            .collect()),
        MediaDeviceKind::AudioOutput => Ok(crate::speakers::system_host()
            .output_devices()?
            .map(|device| Described::of(&device))
            .collect()),
        MediaDeviceKind::VideoInput => Ok(Vec::new()),
    }
}

/// The audio devices of one direction, as the platform trait lists them.
///
/// # Errors
///
/// [`cpal::Error`] when the host refuses to enumerate that direction.
pub fn list_audio_devices(kind: MediaDeviceKind) -> Result<Vec<MediaDevice>, cpal::Error> {
    Ok(audio_devices(kind, &described(kind)?))
}

/// Microphones and speakers through `cpal`.
///
/// Stateless: each call asks the host afresh, so the value can be shared freely.
#[derive(Debug, Default, Clone, Copy)]
pub struct CpalAudioDevices;

impl photon_platform::AudioDevices for CpalAudioDevices {
    fn capabilities(&self) -> photon_platform::AudioDevicesCaps {
        photon_platform::AudioDevicesCaps {
            input: true,
            output: true,
            // `AudioPlayer` opens the host's default output and has no device parameter.
            select_output: false,
        }
    }

    fn list_inputs(
        &self,
    ) -> photon_platform::BoxFuture<
        '_,
        Result<Vec<MediaDevice>, photon_platform::AudioDeviceError>,
    > {
        Box::pin(async move {
            list_audio_devices(MediaDeviceKind::AudioInput).map_err(|source| {
                photon_platform::AudioDeviceError::Backend {
                    source: Box::new(source),
                }
            })
        })
    }

    fn list_outputs(
        &self,
    ) -> photon_platform::BoxFuture<
        '_,
        Result<Vec<MediaDevice>, photon_platform::AudioDeviceError>,
    > {
        Box::pin(async move {
            list_audio_devices(MediaDeviceKind::AudioOutput).map_err(|source| {
                photon_platform::AudioDeviceError::Backend {
                    source: Box::new(source),
                }
            })
        })
    }

    fn start_capture(
        &self,
        device_id: Option<String>,
        sink: photon_platform::AudioFrameSink,
    ) -> photon_platform::BoxFuture<
        '_,
        Result<photon_platform::CaptureHandle, photon_platform::AudioDeviceError>,
    > {
        Box::pin(async move {
            start_capture_thread(device_id, sink)
        })
    }

    fn start_playback(
        &self,
        device_id: Option<String>,
    ) -> photon_platform::BoxFuture<
        '_,
        Result<photon_platform::AudioPlayback, photon_platform::AudioDeviceError>,
    > {
        Box::pin(async move {
            // `select_output` is false: the player cannot be pointed at a named device.
            if device_id.is_some() {
                return Err(photon_platform::AudioDeviceError::Unsupported {
                    direction: "output",
                });
            }
            start_playback_thread()
        })
    }
}

/// The label a device error names when the request did not name a device.
const DEFAULT_DEVICE: &str = "default";

/// How long a capture or playback thread may take to open its device.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a capture pump waits for a buffer before it looks whether to stop. Whoever stops
/// a capture waits for its pump, so this is short; buffers come more often than this.
pub(crate) const PUMP_LOOK: Duration = Duration::from_millis(50);

/// How often a held playback stream looks whether to stop.
const POLL_INTERVAL: Duration = Duration::from_millis(5);

/// Why a [`pump`] stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PumpEnd {
    /// The stop flag was set.
    Stopped,
    /// `failed` reported the source dead while it had nothing to deliver.
    Failed,
}

/// Deliver items from `next` to `deliver` until `stop` is set or the source reports `failed`.
///
/// `next` waits for an item, for up to [`PUMP_LOOK`], and answers `None` if none came.
/// Shared by the capture pumps
/// so that their loops can be tested without a device.
pub(crate) fn pump<T>(
    stop: &AtomicBool,
    mut next: impl FnMut() -> Option<T>,
    mut failed: impl FnMut() -> bool,
    mut deliver: impl FnMut(T),
) -> PumpEnd {
    while !stop.load(Ordering::Relaxed) {
        match next() {
            Some(item) => deliver(item),
            None if failed() => return PumpEnd::Failed,
            None => {}
        }
    }
    PumpEnd::Stopped
}

/// Block, polling every [`POLL_INTERVAL`], until `stop` is set. Holds a playback stream open.
pub(crate) fn hold_until_stopped(stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// Ask a thread to stop and wait for it. A thread that panicked is reported, not ignored.
pub(crate) fn stop_thread(
    stop: &AtomicBool,
    thread: JoinHandle<()>,
) -> Result<(), photon_platform::CaptureStopError> {
    stop.store(true, Ordering::Relaxed);
    thread
        .join()
        .map_err(|_| photon_platform::CaptureStopError::Backend {
            source: Box::new(std::io::Error::other("audio thread panicked")),
        })
}

fn capture_error(error: CaptureError, device_id: String) -> photon_platform::AudioDeviceError {
    match error {
        CaptureError::NoDevice => photon_platform::AudioDeviceError::NotFound { device_id },
        other => photon_platform::AudioDeviceError::Backend {
            source: Box::new(other),
        },
    }
}

/// Open the input on its own thread (the stream is not required to be `Send`) and pump its
/// buffers into `sink` until the returned handle stops.
fn start_capture_thread(
    device_id: Option<String>,
    sink: photon_platform::AudioFrameSink,
) -> Result<photon_platform::CaptureHandle, photon_platform::AudioDeviceError> {
    let stop = Arc::new(AtomicBool::new(false));
    let label = device_id.clone().unwrap_or_else(|| DEFAULT_DEVICE.to_owned());
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), CaptureError>>();
    let thread_stop = Arc::clone(&stop);
    let pump = std::thread::Builder::new()
        .name("audio-platform-capture".to_owned())
        .spawn(move || {
            let capturer = match AudioCapturer::start_on_device(device_id.as_deref()) {
                Ok(capturer) => {
                    let _ = ready_tx.send(Ok(()));
                    capturer
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            pump(
                &thread_stop,
                || capturer.recv_timeout(PUMP_LOOK),
                || false,
                |frame| (*sink)(frame),
            );
        })
        .map_err(|source| photon_platform::AudioDeviceError::Backend {
            source: Box::new(source),
        })?;

    match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(())) => Ok(photon_platform::CaptureHandle::new(move || {
            stop_thread(&stop, pump)
        })),
        Ok(Err(error)) => {
            let _ = pump.join();
            Err(capture_error(error, label))
        }
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err(photon_platform::AudioDeviceError::Backend {
                source: Box::new(std::io::Error::other("audio capture did not start in time")),
            })
        }
    }
}

/// The track id every platform playback frame is queued under.
const PLAYBACK_TRACK: &str = "platform-playback";

/// Open the default output on its own thread and keep it alive until the handle stops.
fn start_playback_thread()
-> Result<photon_platform::AudioPlayback, photon_platform::AudioDeviceError> {
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel::<Result<AudioSink, PlaybackError>>();
    let thread_stop = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("audio-platform-playback".to_owned())
        .spawn(move || {
            let player = match AudioPlayer::start() {
                Ok(player) => {
                    let _ = ready_tx.send(Ok(player.sink()));
                    player
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                    return;
                }
            };
            hold_until_stopped(&thread_stop);
            // Dropping the player here closes the output stream.
            drop(player);
        })
        .map_err(|source| photon_platform::AudioDeviceError::Backend {
            source: Box::new(source),
        })?;

    let sink = match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(sink)) => sink,
        Ok(Err(error)) => {
            let _ = thread.join();
            return Err(match error {
                PlaybackError::NoDevice => photon_platform::AudioDeviceError::NotFound {
                    device_id: DEFAULT_DEVICE.to_owned(),
                },
                other => photon_platform::AudioDeviceError::Backend {
                    source: Box::new(other),
                },
            });
        }
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            return Err(photon_platform::AudioDeviceError::Backend {
                source: Box::new(std::io::Error::other(
                    "audio playback did not start in time",
                )),
            });
        }
    };
    let frame_sink: photon_platform::AudioFrameSink =
        Arc::new(move |frame: AudioFrame| sink.play(PLAYBACK_TRACK, frame));
    Ok(photon_platform::AudioPlayback {
        sink: frame_sink,
        handle: photon_platform::CaptureHandle::new(move || stop_thread(&stop, thread)),
    })
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]
mod tests {
    use super::*;

    #[test]
    fn a_video_input_is_no_audio_device() {
        assert!(matches!(
            described(MediaDeviceKind::VideoInput),
            Ok(devices) if devices.is_empty()
        ));
    }

    fn microphone(id: &str, label: &str) -> Described {
        Described {
            id: Some(id.to_owned()),
            label: Some(label.to_owned()),
        }
    }

    /// The id the picker has for the first of `microphones`.
    fn id_of_first(microphones: &[Described]) -> String {
        audio_devices(MediaDeviceKind::AudioInput, microphones)[0]
            .id
            .clone()
    }

    #[test]
    fn a_kept_microphone_is_found_wherever_it_is_in_the_list() {
        let yeti = microphone("alsa:front:CARD=Yeti,DEV=0", "Yeti");
        let webcam = microphone("alsa:front:CARD=C920,DEV=0", "C920");
        let kept = id_of_first(std::slice::from_ref(&yeti));
        assert_eq!(position_of(&[webcam.clone(), yeti], &kept), Some(1));
        assert_eq!(position_of(&[webcam], &kept), None);
    }

    #[test]
    fn a_kept_microphone_is_not_another_that_took_its_card_number() {
        let kept = id_of_first(&[microphone("alsa:hw:CARD=2,DEV=0", "Yeti")]);
        let webcam = microphone("alsa:hw:CARD=2,DEV=0", "C920");
        assert_eq!(position_of(&[webcam], &kept), None);
    }

    #[test]
    fn a_microphone_the_host_has_no_name_for_is_known_by_place_and_label() {
        let nameless = |label: &str| Described {
            id: None,
            label: Some(label.to_owned()),
        };
        let kept = id_of_first(&[nameless("Yeti")]);
        assert_eq!(position_of(&[nameless("Yeti")], &kept), Some(0));
        assert_eq!(position_of(&[nameless("C920")], &kept), None);
    }

    #[test]
    fn stop_thread_reports_a_thread_that_panicked() {
        let stop = AtomicBool::new(false);
        let thread: JoinHandle<()> = std::thread::spawn(|| panic!("boom"));
        assert!(matches!(
            stop_thread(&stop, thread),
            Err(photon_platform::CaptureStopError::Backend { .. })
        ));
    }

    #[test]
    fn stop_thread_sets_the_flag_and_waits_for_a_clean_exit() {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || hold_until_stopped(&thread_stop));
        // Run the stop on its own thread so a stop that never returns fails the test instead of
        // hanging it. Without the bound, a `hold_until_stopped` that ignores a flag already set
        // would spin forever.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(stop_thread(&stop, thread).is_ok());
        });
        assert!(
            rx.recv_timeout(Duration::from_secs(5))
                .expect("stop_thread returned after the flag was set"),
            "stop_thread reported a clean exit as a failure"
        );
    }

    #[test]
    fn pump_delivers_what_arrives_and_stops_when_told() {
        let stop = AtomicBool::new(false);
        let mut script = vec![None, Some(7_u8)].into_iter();
        let mut delivered = Vec::new();
        let end = pump(
            &stop,
            || script.next().flatten(),
            || false,
            |item| {
                delivered.push(item);
                stop.store(true, Ordering::Relaxed);
            },
        );
        assert_eq!(end, PumpEnd::Stopped);
        assert_eq!(delivered, vec![7]);
    }

    #[test]
    fn pump_reports_a_source_that_failed_while_idle() {
        // Runs on its own thread so that a pump which never returns fails the test by
        // timing out rather than hanging the suite.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let stop = AtomicBool::new(false);
            let end = pump(&stop, || None::<u8>, || true, |_| {});
            let _ = tx.send(end);
        });
        let end = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("pump returned");
        assert_eq!(end, PumpEnd::Failed);
    }

    #[test]
    fn hold_until_stopped_blocks_until_the_flag_is_set() {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            hold_until_stopped(&thread_stop);
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "returned before stop was set"
        );
        stop.store(true, Ordering::Relaxed);
        rx.recv_timeout(Duration::from_secs(5))
            .expect("returned after stop was set");
    }
}
