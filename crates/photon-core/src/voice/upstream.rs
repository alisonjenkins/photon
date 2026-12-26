//! Stepping aside for processing that already happens before Photon reads the microphone
//! (spec 020 T041).
//!
//! When Easy Effects, a filter chain, `NoiseTorch` or the OS already cleans the microphone,
//! Photon's noise suppression, automatic gain and low cut are turned off rather than run twice.
//! Echo cancellation stays on, because the processor upstream cannot hear what Photon plays,
//! unless the person chose to defer it too (D4). "Use Photon's anyway" on a microphone keeps
//! every stage as chosen.

use std::sync::Arc;

use photon_api::Millis;
use photon_api::voice::{NoiseSuppression, Upstream, UpstreamVm, VoicePrefs, VoiceStages};
use photon_text::tr;

/// What the platform's probe found ahead of the microphone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamFinding {
    pub processor: Upstream,
    pub latency: Option<Millis>,
    /// The microphone it was found on, as "Use Photon's anyway" keeps it.
    pub device: Arc<str>,
}

impl UpstreamFinding {
    /// What the Voice page says of this finding, given `prefs`.
    #[must_use]
    pub fn vm(&self, prefs: &VoicePrefs) -> UpstreamVm {
        upstream_vm(
            self.processor.clone(),
            self.latency,
            Some(&self.device),
            prefs,
        )
    }
}

/// What the Voice page says of `processor`, found on `device`, given `prefs`.
#[must_use]
pub fn upstream_vm(
    processor: Upstream,
    latency: Option<Millis>,
    device: Option<&str>,
    prefs: &VoicePrefs,
) -> UpstreamVm {
    let ignored = device.is_some_and(|device| {
        prefs
            .ignore_upstream_on
            .iter()
            .any(|ignored| &**ignored == device)
    });
    UpstreamVm {
        processor,
        latency,
        ignored,
    }
}

/// The stages that run, given `prefs` and what is upstream.
#[must_use]
pub fn in_effect(prefs: &VoicePrefs, upstream: Option<&UpstreamVm>) -> VoiceStages {
    let mut stages = prefs.stages;
    if upstream.is_some_and(|upstream| !upstream.ignored) {
        stages.noise = NoiseSuppression::Off;
        stages.auto_gain = false;
        stages.high_pass = false;
        if prefs.defer_echo_to_upstream {
            stages.echo_cancel = false;
        }
    }
    stages
}

/// The line the Voice page shows about `upstream`.
#[must_use]
pub fn upstream_note(upstream: &UpstreamVm, prefs: &VoicePrefs) -> String {
    let processor = &upstream.processor;
    if upstream.ignored {
        return tr!(
            "{processor} also processes this microphone. Photon's own processing runs too, as you chose.",
            processor = processor
        );
    }
    let off = if prefs.defer_echo_to_upstream {
        tr!(
            "{processor} already processes this microphone, so Photon's noise suppression, automatic gain, low cut and echo cancellation are off.",
            processor = processor
        )
    } else {
        tr!(
            "{processor} already processes this microphone, so Photon's noise suppression, automatic gain and low cut are off.",
            processor = processor
        )
    };
    match upstream.latency {
        Some(latency) => format!("{off} {}", tr!("It adds {delay} ms.", delay = latency.0)),
        None => off,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test fails loudly on a refused edit")]
mod tests {
    use std::sync::Arc;

    use photon_api::voice::{Encoding, InputProfile, Sensitivity, VoiceEdit};

    use super::*;

    fn found(prefs: &VoicePrefs, device: Option<&str>) -> UpstreamVm {
        upstream_vm(Upstream::EasyEffects, None, device, prefs)
    }

    #[test]
    fn with_nothing_upstream_the_chosen_stages_run() {
        let prefs = VoicePrefs::default();
        assert_eq!(in_effect(&prefs, None), prefs.stages);
    }

    #[test]
    fn processing_upstream_turns_off_what_it_already_does_and_keeps_echo_cancel() {
        let prefs = VoicePrefs::default();
        let stages = in_effect(&prefs, Some(&found(&prefs, Some("mic"))));
        assert_eq!(stages.noise, NoiseSuppression::Off);
        assert!(!stages.auto_gain && !stages.high_pass);
        assert!(
            stages.echo_cancel,
            "the processor upstream cannot hear Photon play"
        );
        assert_eq!(stages.sensitivity, Sensitivity::Automatic);
        assert_eq!(stages.encoding, Encoding::Speech);
    }

    #[test]
    fn deferring_echo_turns_echo_cancel_off_too() {
        let prefs = VoicePrefs::default()
            .apply(VoiceEdit::DeferEchoToUpstream(true))
            .expect("a toggle is always taken");
        let stages = in_effect(&prefs, Some(&found(&prefs, None)));
        assert!(!stages.echo_cancel);
    }

    #[test]
    fn music_keeps_its_encoding_with_processing_upstream() {
        let prefs = VoicePrefs::default()
            .apply(VoiceEdit::Profile(InputProfile::MusicAndTeaching))
            .expect("a named profile is pickable");
        let stages = in_effect(&prefs, Some(&found(&prefs, None)));
        assert_eq!(stages.encoding, Encoding::Music);
    }

    #[test]
    fn use_photons_anyway_is_kept_per_microphone() {
        let prefs = VoicePrefs::default()
            .apply(VoiceEdit::IgnoreUpstream {
                device: Arc::from("mic"),
                ignore: true,
            })
            .expect("ignoring is always taken");
        let on_mic = found(&prefs, Some("mic"));
        assert!(on_mic.ignored);
        assert_eq!(in_effect(&prefs, Some(&on_mic)), prefs.stages);

        let elsewhere = found(&prefs, Some("other mic"));
        assert!(!elsewhere.ignored);
        assert_eq!(
            in_effect(&prefs, Some(&elsewhere)).noise,
            NoiseSuppression::Off
        );
        assert!(
            !found(&prefs, None).ignored,
            "the default input names no microphone"
        );
    }

    #[test]
    fn the_note_names_the_processor_and_what_photon_turned_off() {
        let prefs = VoicePrefs::default();
        assert_eq!(
            upstream_note(&found(&prefs, None), &prefs),
            "Easy Effects already processes this microphone, so Photon's noise suppression, \
             automatic gain and low cut are off."
        );
        let deferring = VoicePrefs {
            defer_echo_to_upstream: true,
            ..VoicePrefs::default()
        };
        let late = upstream_vm(Upstream::NoiseTorch, Some(Millis(20)), None, &deferring);
        assert_eq!(
            upstream_note(&late, &deferring),
            "NoiseTorch already processes this microphone, so Photon's noise suppression, \
             automatic gain, low cut and echo cancellation are off. It adds 20 ms."
        );
        let ignored = UpstreamVm {
            ignored: true,
            ..late
        };
        assert_eq!(
            upstream_note(&ignored, &deferring),
            "NoiseTorch also processes this microphone. Photon's own processing runs too, as you \
             chose."
        );
    }
}
