//! The speakers a person can pick, and the one the process plays through.
//!
//! On Linux the speakers are the `PipeWire` sinks, because `ALSA` lists its own plumbing
//! (`hw:`, `dmix`, `sysdefault`) and most of it cannot be opened while `PipeWire` holds the
//! card. The system default still plays through `ALSA`'s default, as it always has.

use std::str::FromStr as _;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cpal::traits::{DeviceTrait as _, HostTrait as _};
use photon_types::{MediaDevice, MediaDeviceKind};

/// The speakers picked, by id; `None` is the system default for `everything`, and the same as
/// `everything` for `ringing`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Picked {
    pub(crate) everything: Option<String>,
    pub(crate) ringing: Option<String>,
}

impl Picked {
    /// The speaker a sound plays through, `ringing` for an incoming call or not.
    pub(crate) fn speaker(&self, ringing: bool) -> Option<&str> {
        let ringing = self.ringing.as_deref().filter(|_| ringing);
        ringing.or(self.everything.as_deref())
    }

    /// Whether that is a speaker of its own, not the one a call plays through.
    pub(crate) fn is_apart(&self, ringing: bool) -> bool {
        self.speaker(ringing) != self.everything.as_deref()
    }
}

static PICKED: Mutex<Picked> = Mutex::new(Picked {
    everything: None,
    ringing: None,
});

fn picks() -> MutexGuard<'static, Picked> {
    PICKED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What is picked now.
pub(crate) fn picked() -> Picked {
    picks().clone()
}

/// Note that everything plays through `speaker` from now on.
pub(crate) fn note_speaker(speaker: Option<String>) {
    picks().everything = speaker;
}

/// Ring for incoming calls through `speaker` from now on, an id from [`list_speakers`], or
/// through the one everything plays through for `None`. Opens nothing; the next ring does.
pub fn choose_ring_speaker(speaker: Option<String>) {
    picks().ringing = speaker;
}

/// The host the microphones and the default output are opened on.
///
/// `cpal` would answer with `PipeWire` now that its host is built in; the capture path and its
/// device ids were measured on `ALSA`.
pub(crate) fn system_host() -> cpal::Host {
    cpal::HostId::from_str("alsa")
        .ok()
        .and_then(|id| cpal::host_from_id(id).ok())
        .unwrap_or_else(cpal::default_host)
}

/// Every speaker that can be picked now. Their ids stay the same between runs.
///
/// Asks the audio server and can take seconds when that is stuck: not for a UI thread.
#[must_use]
pub fn list_speakers() -> Vec<MediaDevice> {
    let host = cpal::default_host();
    match host.output_devices() {
        Ok(devices) => offered(devices.filter_map(|device| {
            Some(Output {
                id: device.id().ok()?.to_string(),
                label: crate::device_enumeration::device_label(&device)?,
                plays: is_speaker(&host, &device),
            })
        })),
        Err(error) => {
            tracing::warn!(%error, "listing the speakers failed");
            Vec::new()
        }
    }
}

/// The speaker [`list_speakers`] gave `id`, if it is there now.
pub(crate) fn find_speaker(id: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    host.output_devices()
        .ok()?
        .filter(|device| is_speaker(&host, device))
        .find(|device| device.id().is_ok_and(|found| found.to_string() == id))
}

/// Whether `device` is a real speaker. The `PipeWire` host also lists what other apps are
/// playing, which have an output side only, and stand-ins for the defaults, which its names
/// give away.
fn is_speaker(host: &cpal::Host, device: &cpal::Device) -> bool {
    if !host.id().name().eq_ignore_ascii_case("pipewire") {
        return true;
    }
    let stand_in = device
        .id()
        .is_ok_and(|id| matches!(id.id(), "sink_default" | "output_default"));
    !stand_in && device.supports_input()
}

/// An output as the host describes it.
struct Output {
    id: String,
    label: String,
    plays: bool,
}

/// The speakers among `outputs`, by name, each id once.
fn offered(outputs: impl Iterator<Item = Output>) -> Vec<MediaDevice> {
    let mut speakers: Vec<MediaDevice> = outputs
        .filter(|output| output.plays)
        .map(|output| MediaDevice {
            id: output.id,
            label: output.label,
            kind: MediaDeviceKind::AudioOutput,
        })
        .collect();
    speakers.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
    speakers.dedup_by(|a, b| a.id == b.id);
    speakers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(id: &str, label: &str, plays: bool) -> Output {
        Output {
            id: id.to_owned(),
            label: label.to_owned(),
            plays,
        }
    }

    #[test]
    fn speakers_are_offered_by_name_once_each_and_nothing_else_is() {
        let found = offered(
            [
                output("pipewire:usb", "USB headset", true),
                output("pipewire:hdmi", "HDMI", true),
                output("pipewire:music", "Music player", false),
                output("pipewire:usb", "USB headset", true),
            ]
            .into_iter(),
        );
        let ids: Vec<&str> = found.iter().map(|speaker| &*speaker.id).collect();
        assert_eq!(ids, ["pipewire:hdmi", "pipewire:usb"]);
        assert!(
            found
                .iter()
                .all(|speaker| speaker.kind == MediaDeviceKind::AudioOutput)
        );
    }

    #[test]
    fn only_ringing_goes_to_the_speaker_picked_for_it() {
        let mut picked = Picked::default();
        assert_eq!((picked.speaker(true), picked.is_apart(true)), (None, false));
        picked.everything = Some("headset".to_owned());
        assert_eq!(picked.speaker(true), Some("headset"));
        assert!(!picked.is_apart(true));
        picked.ringing = Some("desk".to_owned());
        assert_eq!((picked.speaker(true), picked.is_apart(true)), (Some("desk"), true));
        assert_eq!(picked.speaker(false), Some("headset"));
        assert!(!picked.is_apart(false));
        picked.ringing.clone_from(&picked.everything);
        assert!(!picked.is_apart(true), "two streams would play on one speaker");
    }

    #[test]
    fn a_speaker_that_is_not_there_is_not_found() {
        assert!(find_speaker("pipewire:not-a-speaker").is_none());
    }
}
