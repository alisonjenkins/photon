//! What the user is told when the app cannot start (FR-025): no usable GPU adapter.
//!
//! The decision is pure ([`check_gpu`]); [`platform::probe_gpu`](crate::platform::probe_gpu)
//! gathers the probe. The probe stays per GUI, but the words are the core's ([`MessageId`]), so
//! every GUI says the same. Without an adapter Bevy cannot draw anything, not even this text,
//! so `main` shows the explanation on the terminal and in the log, and exits non-zero.

use photon_api::strings::{MessageId, StringsApi};

/// What the adapter probe found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuProbe {
    /// An adapter exists. `software` marks a CPU rasteriser: slow, but it renders.
    Found {
        adapter_name: String,
        software: bool,
    },
    /// The system has no adapter the renderer could use.
    NotFound,
    /// This target cannot be probed before the renderer starts; the renderer reports its own.
    Unchecked,
}

/// A reason the app cannot start, with text for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupError {
    NoGpuAdapter,
}

impl StartupError {
    /// One short line naming the problem.
    #[must_use]
    pub const fn title(self) -> MessageId {
        match self {
            Self::NoGpuAdapter => MessageId::NoGpuAdapter,
        }
    }

    /// Short lines saying what to check, one idea per line.
    #[must_use]
    pub const fn explanation(self) -> MessageId {
        match self {
            Self::NoGpuAdapter => MessageId::NoGpuAdapterHelp,
        }
    }

    /// The title and the explanation, in the words of `S`, the core's table.
    #[must_use]
    pub fn text<S: StringsApi>(self) -> (&'static str, &'static str) {
        (S::text(self.title()), S::text(self.explanation()))
    }
}

/// Decide from the probe whether the app can start.
///
/// # Errors
/// Returns [`StartupError::NoGpuAdapter`] when the probe found no adapter.
pub const fn check_gpu(probe: &GpuProbe) -> Result<(), StartupError> {
    match probe {
        GpuProbe::NotFound => Err(StartupError::NoGpuAdapter),
        GpuProbe::Found { .. } | GpuProbe::Unchecked => Ok(()),
    }
}
