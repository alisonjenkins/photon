//! Whether the microphone is already processed before Photon reads it (spec 020, lane V4).
//!
//! Easy Effects, a `PipeWire` filter chain or `NoiseTorch` may already remove noise and level
//! the voice. Photon then turns its own copies of those stages off rather than process the
//! audio twice. Each OS answers through its own [`UpstreamProbe`]; the core asks only when the
//! microphone changes, never per frame.

use crate::{BoxError, MaybeSend, MaybeSync};

/// Something outside Photon that already processes the microphone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UpstreamProcessor {
    EasyEffects,
    /// A `PipeWire` filter chain, such as the `RNNoise` or `DeepFilterNet` set-ups; `name` is
    /// what its node calls itself.
    FilterChain {
        name: String,
    },
    NoiseTorch,
    /// The operating system's voice isolation (macOS) or the phone's voice processing.
    OsVoiceIsolation,
    /// Windows' Voice Focus or Studio Effects.
    OsVoiceFocus,
}

/// What a probe found on the microphone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamFound {
    pub processor: UpstreamProcessor,
    /// The delay the processor adds, in milliseconds, where the OS reports it.
    pub latency_ms: Option<u32>,
}

/// Why a probe could not answer. The core then assumes nothing is upstream.
#[derive(Debug, thiserror::Error)]
#[error("could not ask the audio system what processes the microphone")]
pub struct ProbeError(#[source] pub BoxError);

/// Answers "is this microphone already processed, by what, and how late is it?".
pub trait UpstreamProbe: MaybeSend + MaybeSync {
    /// What processes `device` before Photon reads it, if anything. `device` is the
    /// microphone's name as the device list gives it; `None` is the system's default input.
    /// A probe that cannot tell the named device apart looks at the default input.
    ///
    /// # Errors
    /// [`ProbeError`] when the audio system could not be asked.
    fn probe(&self, device: Option<&str>) -> Result<Option<UpstreamFound>, ProbeError>;
}

/// A build that cannot look upstream: it never finds anything.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoUpstreamProbe;

impl UpstreamProbe for NoUpstreamProbe {
    fn probe(&self, _device: Option<&str>) -> Result<Option<UpstreamFound>, ProbeError> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_with_no_probe_finds_nothing_upstream() {
        assert!(matches!(NoUpstreamProbe.probe(None), Ok(None)));
        assert!(matches!(NoUpstreamProbe.probe(Some("USB mic")), Ok(None)));
    }

    #[test]
    fn a_probe_error_says_what_could_not_be_asked() {
        let error = ProbeError(Box::from("no daemon"));
        assert_eq!(
            error.to_string(),
            "could not ask the audio system what processes the microphone"
        );
        assert_eq!(
            std::error::Error::source(&error).map(ToString::to_string),
            Some("no daemon".to_owned())
        );
    }
}
