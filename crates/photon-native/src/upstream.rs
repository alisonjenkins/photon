//! Asking the platform what processes the microphone before Photon (spec 020, lane V4).
//!
//! The native microphone is the system's default input, so the probe looks at that. What it
//! finds goes to the call's [`VoiceControl`], and the Voice page turns Photon's own copies of
//! those stages off.

use std::sync::Arc;

use photon_platform::{UpstreamProbe, UpstreamProcessor};
use photon_api::Millis;
use photon_api::voice::Upstream;
use photon_core::voice::{UpstreamFinding, VoiceControl};

/// The probe this build has: `PipeWire`'s on Linux, and none elsewhere.
#[cfg(target_os = "linux")]
type Probe = photon_media::upstream::PipewireUpstreamProbe;
#[cfg(not(target_os = "linux"))]
type Probe = photon_platform::NoUpstreamProbe;

/// The microphone name "Use Photon's anyway" keeps for the system's default input.
pub const DEFAULT_INPUT: &str = "default";

/// Probe on a thread of its own and tell `voice` what was found.
///
/// A probe takes a round trip to the audio server, so it never runs on the caller's thread.
/// Run it when a call's microphone starts.
pub fn probe_upstream(voice: Arc<VoiceControl>) {
    let spawned = std::thread::Builder::new()
        .name("voice-upstream-probe".to_owned())
        .spawn(move || voice.set_upstream(probe_default_input(&Probe::default())));
    if let Err(error) = spawned {
        tracing::warn!(%error, "voice upstream probe: no thread; assuming nothing upstream");
    }
}

/// What `probe` finds on the default input, as the core keeps it.
pub fn probe_default_input(probe: &impl UpstreamProbe) -> Option<UpstreamFinding> {
    match probe.probe(None) {
        Ok(found) => found.map(|found| UpstreamFinding {
            processor: processor(found.processor),
            latency: found.latency_ms.map(|ms| Millis(u64::from(ms))),
            device: Arc::from(DEFAULT_INPUT),
        }),
        Err(error) => {
            tracing::warn!(
                %error,
                source = ?std::error::Error::source(&error),
                "voice upstream probe failed"
            );
            None
        }
    }
}

fn processor(found: UpstreamProcessor) -> Upstream {
    match found {
        UpstreamProcessor::EasyEffects => Upstream::EasyEffects,
        UpstreamProcessor::FilterChain { name } => Upstream::FilterChain { name },
        UpstreamProcessor::NoiseTorch => Upstream::NoiseTorch,
        UpstreamProcessor::OsVoiceIsolation => Upstream::OsVoiceIsolation,
        UpstreamProcessor::OsVoiceFocus => Upstream::OsVoiceFocus,
    }
}

#[cfg(test)]
#[allow(clippy::panic_in_result_fn, reason = "a test that panics is a failing test")]
mod tests {
    use photon_platform::{ProbeError, UpstreamFound};

    use super::*;

    struct Finds(Option<UpstreamProcessor>);

    impl UpstreamProbe for Finds {
        fn probe(&self, device: Option<&str>) -> Result<Option<UpstreamFound>, ProbeError> {
            assert_eq!(device, None, "the native microphone is the default input");
            Ok(self.0.clone().map(|processor| UpstreamFound {
                processor,
                latency_ms: Some(12),
            }))
        }
    }

    struct Fails;

    impl UpstreamProbe for Fails {
        fn probe(&self, _device: Option<&str>) -> Result<Option<UpstreamFound>, ProbeError> {
            Err(ProbeError(Box::from("no daemon")))
        }
    }

    #[test]
    fn what_the_probe_finds_on_the_default_input_is_what_the_core_keeps() {
        assert_eq!(
            probe_default_input(&Finds(Some(UpstreamProcessor::FilterChain {
                name: "Noise Canceling source".to_owned()
            }))),
            Some(UpstreamFinding {
                processor: Upstream::FilterChain {
                    name: "Noise Canceling source".to_owned()
                },
                latency: Some(Millis(12)),
                device: Arc::from(DEFAULT_INPUT),
            })
        );
        assert_eq!(probe_default_input(&Finds(None)), None);
        assert_eq!(
            probe_default_input(&Fails),
            None,
            "a probe that cannot ask assumes nothing upstream"
        );
    }

    #[test]
    fn each_processor_keeps_its_name() {
        assert_eq!(
            processor(UpstreamProcessor::EasyEffects),
            Upstream::EasyEffects
        );
        assert_eq!(
            processor(UpstreamProcessor::NoiseTorch),
            Upstream::NoiseTorch
        );
        assert_eq!(
            processor(UpstreamProcessor::OsVoiceIsolation),
            Upstream::OsVoiceIsolation
        );
        assert_eq!(
            processor(UpstreamProcessor::OsVoiceFocus),
            Upstream::OsVoiceFocus
        );
    }
}
