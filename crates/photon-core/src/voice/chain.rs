//! [`VoiceChain`]: the stages in their order, made on demand, dropped when off or failed.

use std::sync::Arc;

use elementium_platform::voice::{
    EchoCanceller, GainControl, HighPass, NoiseStrength, NoiseSuppressor, STAGE_FRAME, StageError,
    StageKind, VoiceBackends, VoiceProbability,
};
use photon_api::voice::{NoiseSuppression, VoiceStages};

use super::gate::Gate;

/// What one call to [`VoiceChain::process`] or [`VoiceChain::configure`] found.
#[derive(Debug, Default)]
pub struct ChainReport {
    /// Stages that failed and are now left out for good, each with why.
    pub failures: Vec<StageError>,
    /// The last frame's voice probability, when a noise suppressor ran on it.
    pub voice: Option<VoiceProbability>,
    /// Samples at the end that did not fill a stage frame and passed untouched.
    pub unaligned: usize,
}

/// The microphone's stages in their order: low cut, echo cancellation, noise suppression,
/// gain, then the gate.
pub struct VoiceChain {
    backends: Arc<dyn VoiceBackends>,
    high_pass: Option<Box<dyn HighPass>>,
    echo: Option<Box<dyn EchoCanceller>>,
    noise: Option<(NoiseStrength, Box<dyn NoiseSuppressor>)>,
    gain: Option<Box<dyn GainControl>>,
    gate: Gate,
    /// Stages that failed, left out until the chain is made again.
    failed: Vec<StageKind>,
}

impl std::fmt::Debug for VoiceChain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceChain")
            .field("high_pass", &self.high_pass.is_some())
            .field("echo", &self.echo.is_some())
            .field("noise", &self.noise.as_ref().map(|(strength, _)| *strength))
            .field("gain", &self.gain.is_some())
            .field("gate", &self.gate)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

const fn noise_kind(strength: NoiseStrength) -> StageKind {
    match strength {
        NoiseStrength::Standard => StageKind::NoiseStandard,
        NoiseStrength::Strong { .. } => StageKind::NoiseStrong,
    }
}

const fn strength_of(noise: NoiseSuppression) -> Option<NoiseStrength> {
    match noise {
        NoiseSuppression::Off => None,
        NoiseSuppression::Standard => Some(NoiseStrength::Standard),
        NoiseSuppression::Strong { max_reduction } => Some(NoiseStrength::Strong {
            max_reduction_db: match max_reduction {
                Some(limit) => Some(limit.0),
                None => None,
            },
        }),
    }
}

impl VoiceChain {
    /// A chain with every stage off, which makes stages from `backends` as they are turned on.
    #[must_use]
    pub fn new(backends: Arc<dyn VoiceBackends>) -> Self {
        Self {
            backends,
            high_pass: None,
            echo: None,
            noise: None,
            gain: None,
            gate: Gate::new(photon_api::voice::Sensitivity::Off),
            failed: Vec::new(),
        }
    }

    /// Which stages exist now, for diagnostics.
    #[must_use]
    pub fn running(&self) -> Vec<StageKind> {
        let mut running = Vec::new();
        if self.high_pass.is_some() {
            running.push(StageKind::HighPass);
        }
        if self.echo.is_some() {
            running.push(StageKind::EchoCancel);
        }
        if let Some((strength, _)) = &self.noise {
            running.push(noise_kind(*strength));
        }
        if self.gain.is_some() {
            running.push(StageKind::Gain);
        }
        running
    }

    /// Run exactly `stages`: make what is newly on, drop what is now off. A stage that cannot
    /// be made is reported and left out.
    pub fn configure(&mut self, stages: &VoiceStages) -> ChainReport {
        let mut report = ChainReport::default();
        self.gate.set(stages.sensitivity);
        let backends = Arc::clone(&self.backends);
        let high_pass = self.high_pass.take();
        self.high_pass = self.keep_or_make(
            high_pass,
            stages.high_pass,
            StageKind::HighPass,
            || backends.high_pass(),
            &mut report,
        );
        let echo = self.echo.take();
        self.echo = self.keep_or_make(
            echo,
            stages.echo_cancel,
            StageKind::EchoCancel,
            || backends.echo_canceller(),
            &mut report,
        );
        let gain = self.gain.take();
        self.gain = self.keep_or_make(
            gain,
            stages.auto_gain,
            StageKind::Gain,
            || backends.gain_control(),
            &mut report,
        );
        let wanted = strength_of(stages.noise);
        self.noise = match (self.noise.take(), wanted) {
            (Some((strength, stage)), Some(want)) if strength == want => Some((strength, stage)),
            (_, None) => None,
            (_, Some(want)) => self
                .keep_or_make(
                    None,
                    true,
                    noise_kind(want),
                    || backends.noise_suppressor(want),
                    &mut report,
                )
                .map(|stage| (want, stage)),
        };
        report
    }

    fn keep_or_make<T: ?Sized>(
        &mut self,
        current: Option<Box<T>>,
        on: bool,
        kind: StageKind,
        make: impl FnOnce() -> Result<Box<T>, StageError>,
        report: &mut ChainReport,
    ) -> Option<Box<T>> {
        if !on || self.failed.contains(&kind) {
            return None;
        }
        if current.is_some() {
            return current;
        }
        match make() {
            Ok(stage) => {
                tracing::info!(stage = %kind, "voice.stage_started");
                Some(stage)
            }
            Err(error) => {
                self.fail(error, report);
                None
            }
        }
    }

    fn fail(&mut self, error: StageError, report: &mut ChainReport) {
        let kind = error.stage();
        tracing::warn!(stage = %kind, %error, "voice.stage_failed; going on without it");
        if !self.failed.contains(&kind) {
            self.failed.push(kind);
        }
        report.failures.push(error);
    }

    /// Tell the echo canceller what was just played, mono at 48 kHz.
    pub fn played(&mut self, far: &[f32]) -> ChainReport {
        let mut report = ChainReport::default();
        let Some(echo) = self.echo.as_mut() else {
            return report;
        };
        let mut chunks = far.chunks_exact(STAGE_FRAME);
        let mut failed = None;
        for chunk in &mut chunks {
            if let Err(error) = echo.played(chunk) {
                failed = Some(error);
                break;
            }
        }
        report.unaligned = chunks.remainder().len();
        if let Some(error) = failed {
            self.echo = None;
            self.fail(error, &mut report);
        }
        report
    }

    /// Process `mono` (48 kHz) in place, one stage frame at a time. Samples past the last
    /// whole frame pass untouched and are counted in [`ChainReport::unaligned`].
    pub fn process(&mut self, mono: &mut [f32]) -> ChainReport {
        let mut report = ChainReport::default();
        let mut chunks = mono.chunks_exact_mut(STAGE_FRAME);
        for frame in &mut chunks {
            self.process_frame(frame, &mut report);
        }
        report.unaligned = chunks.into_remainder().len();
        report
    }

    fn process_frame(&mut self, frame: &mut [f32], report: &mut ChainReport) {
        if let Some(stage) = self.high_pass.as_mut()
            && let Err(error) = stage.filter(frame)
        {
            self.high_pass = None;
            self.fail(error, report);
        }
        if let Some(stage) = self.echo.as_mut()
            && let Err(error) = stage.cancel(frame)
        {
            self.echo = None;
            self.fail(error, report);
        }
        let mut voice = None;
        if let Some((_, stage)) = self.noise.as_mut() {
            match stage.suppress(frame) {
                Ok(probability) => voice = Some(probability),
                Err(error) => {
                    self.noise = None;
                    self.fail(error, report);
                }
            }
        }
        if let Some(stage) = self.gain.as_mut()
            && let Err(error) = stage.apply(frame)
        {
            self.gain = None;
            self.fail(error, report);
        }
        self.gate.apply(frame, voice);
        report.voice = voice;
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::Mutex;

    use photon_api::voice::{Decibels, InputProfile, Sensitivity};

    use super::*;

    /// What the fake stages did, in order.
    type Log = Arc<Mutex<Vec<String>>>;

    fn note(log: &Log, line: impl Into<String>) {
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(line.into());
    }

    fn lines(log: &Log) -> Vec<String> {
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    struct Fake {
        log: Log,
        name: &'static str,
        fail_on: Option<usize>,
        calls: usize,
    }

    impl Fake {
        fn step(&mut self, kind: StageKind) -> Result<(), StageError> {
            self.calls = self.calls.saturating_add(1);
            note(&self.log, self.name);
            if self.fail_on == Some(self.calls) {
                return Err(StageError::NotBuilt { stage: kind });
            }
            Ok(())
        }
    }

    impl HighPass for Fake {
        fn filter(&mut self, _: &mut [f32]) -> Result<(), StageError> {
            self.step(StageKind::HighPass)
        }
    }

    impl EchoCanceller for Fake {
        fn played(&mut self, _: &[f32]) -> Result<(), StageError> {
            note(&self.log, "played");
            Ok(())
        }

        fn cancel(&mut self, _: &mut [f32]) -> Result<(), StageError> {
            self.step(StageKind::EchoCancel)
        }
    }

    impl NoiseSuppressor for Fake {
        fn suppress(&mut self, frame: &mut [f32]) -> Result<VoiceProbability, StageError> {
            self.step(StageKind::NoiseStandard)?;
            frame.fill(0.25);
            Ok(VoiceProbability(0.9))
        }
    }

    impl GainControl for Fake {
        fn apply(&mut self, _: &mut [f32]) -> Result<(), StageError> {
            self.step(StageKind::Gain)
        }
    }

    #[derive(Default)]
    struct Backends {
        log: Log,
        /// A stage that fails on its nth frame.
        fail: Option<(StageKind, usize)>,
        /// A stage that cannot be made.
        missing: Option<StageKind>,
    }

    impl Backends {
        fn fake(&self, kind: StageKind, name: &'static str) -> Result<Box<Fake>, StageError> {
            if self.missing == Some(kind) {
                return Err(StageError::NotBuilt { stage: kind });
            }
            note(&self.log, format!("make {name}"));
            Ok(Box::new(Fake {
                log: Arc::clone(&self.log),
                name,
                fail_on: self
                    .fail
                    .filter(|(stage, _)| *stage == kind)
                    .map(|(_, n)| n),
                calls: 0,
            }))
        }
    }

    impl VoiceBackends for Backends {
        fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError> {
            Ok(self.fake(StageKind::HighPass, "high_pass")?)
        }

        fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError> {
            Ok(self.fake(StageKind::EchoCancel, "echo")?)
        }

        fn noise_suppressor(
            &self,
            strength: NoiseStrength,
        ) -> Result<Box<dyn NoiseSuppressor>, StageError> {
            Ok(self.fake(
                noise_kind(strength),
                match strength {
                    NoiseStrength::Standard => "standard",
                    NoiseStrength::Strong { .. } => "strong",
                },
            )?)
        }

        fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError> {
            Ok(self.fake(StageKind::Gain, "gain")?)
        }
    }

    fn chain(backends: Backends) -> (VoiceChain, Log) {
        let log = Arc::clone(&backends.log);
        (VoiceChain::new(Arc::new(backends)), log)
    }

    fn stages(profile: InputProfile) -> VoiceStages {
        VoiceStages::of(profile).unwrap_or_else(|| panic!("{profile:?} has stages"))
    }

    fn frames(count: usize) -> Vec<f32> {
        vec![0.5; STAGE_FRAME.saturating_mul(count)]
    }

    #[test]
    fn a_new_chain_runs_nothing_and_makes_nothing() {
        let (mut chain, log) = chain(Backends::default());
        let mut audio = frames(2);
        let report = chain.process(&mut audio);
        assert_eq!(audio, frames(2));
        assert!(lines(&log).is_empty());
        assert!(report.failures.is_empty() && report.voice.is_none());
    }

    #[test]
    fn the_voice_profile_runs_every_stage_in_order_on_each_frame() {
        let (mut chain, log) = chain(Backends::default());
        assert!(
            chain
                .configure(&stages(InputProfile::Voice))
                .failures
                .is_empty()
        );
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        chain.process(&mut frames(2));
        let one = ["high_pass", "echo", "standard", "gain"];
        assert_eq!(lines(&log), [one, one].concat());
    }

    #[test]
    fn music_and_teaching_runs_only_echo_cancellation_and_never_gates() {
        let (mut chain, log) = chain(Backends::default());
        chain.configure(&stages(InputProfile::MusicAndTeaching));
        assert_eq!(chain.running(), [StageKind::EchoCancel]);
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        let mut quiet = vec![0.000_01; STAGE_FRAME];
        chain.process(&mut quiet);
        assert_eq!(lines(&log), ["echo"]);
        assert_eq!(
            quiet,
            vec![0.000_01; STAGE_FRAME],
            "a quiet passage is kept"
        );
    }

    #[test]
    fn turning_a_stage_off_drops_it_and_on_again_makes_a_fresh_one() {
        let (mut chain, log) = chain(Backends::default());
        let voice = stages(InputProfile::Voice);
        chain.configure(&voice);
        chain.configure(&VoiceStages {
            auto_gain: false,
            ..voice
        });
        assert!(!chain.running().contains(&StageKind::Gain));
        chain.configure(&voice);
        let made = lines(&log)
            .into_iter()
            .filter(|line| line == "make gain")
            .count();
        assert_eq!(made, 2);
    }

    #[test]
    fn an_unchanged_configure_makes_nothing_new() {
        let (mut chain, log) = chain(Backends::default());
        chain.configure(&stages(InputProfile::Voice));
        let before = lines(&log).len();
        chain.configure(&stages(InputProfile::Voice));
        assert_eq!(lines(&log).len(), before);
    }

    #[test]
    fn switching_standard_to_strong_swaps_the_suppressor() {
        let (mut chain, _) = chain(Backends::default());
        chain.configure(&stages(InputProfile::Voice));
        chain.configure(&stages(InputProfile::VoiceIsolation));
        assert!(chain.running().contains(&StageKind::NoiseStrong));
        assert!(!chain.running().contains(&StageKind::NoiseStandard));
    }

    #[test]
    fn a_stage_that_cannot_be_made_is_reported_and_the_rest_run() {
        let (mut chain, _) = chain(Backends {
            missing: Some(StageKind::NoiseStandard),
            ..Backends::default()
        });
        let report = chain.configure(&stages(InputProfile::Voice));
        let failed: Vec<_> = report.failures.iter().map(StageError::stage).collect();
        assert_eq!(failed, [StageKind::NoiseStandard]);
        assert_eq!(
            chain.running(),
            [StageKind::HighPass, StageKind::EchoCancel, StageKind::Gain]
        );
    }

    #[test]
    fn a_stage_that_fails_mid_call_is_left_out_for_good_and_the_audio_goes_on() {
        let (mut chain, log) = chain(Backends {
            fail: Some((StageKind::Gain, 1)),
            ..Backends::default()
        });
        chain.configure(&VoiceStages {
            sensitivity: Sensitivity::Off,
            ..stages(InputProfile::Voice)
        });
        let report = chain.process(&mut frames(2));
        let failed: Vec<_> = report.failures.iter().map(StageError::stage).collect();
        assert_eq!(failed, [StageKind::Gain]);
        assert!(!chain.running().contains(&StageKind::Gain));
        let again = chain.configure(&stages(InputProfile::Voice));
        assert!(again.failures.is_empty(), "it is not made again");
        assert!(!chain.running().contains(&StageKind::Gain));
        let gains = lines(&log).iter().filter(|line| *line == "gain").count();
        assert_eq!(gains, 1);
    }

    #[test]
    fn the_suppressor_s_verdict_reaches_the_gate_and_the_report() {
        let (mut chain, _) = chain(Backends::default());
        chain.configure(&stages(InputProfile::Voice));
        let mut audio = frames(1);
        let report = chain.process(&mut audio);
        assert_eq!(report.voice, Some(VoiceProbability(0.9)));
        assert_eq!(
            audio,
            vec![0.25; STAGE_FRAME],
            "the gate let the voice through"
        );
    }

    #[test]
    fn a_manual_threshold_gates_after_the_stages() {
        let (mut chain, _) = chain(Backends::default());
        chain.configure(&VoiceStages {
            sensitivity: Sensitivity::Threshold(Decibels(-6)),
            ..stages(InputProfile::Voice)
        });
        let mut audio = frames(1);
        chain.process(&mut audio);
        assert!(
            audio.iter().all(|sample| *sample == 0.0),
            "the suppressed level (-12 dBFS) is under -6"
        );
    }

    #[test]
    fn samples_past_the_last_whole_frame_pass_untouched() {
        let (mut chain, _) = chain(Backends::default());
        chain.configure(&stages(InputProfile::Voice));
        let mut audio = vec![0.5; STAGE_FRAME.saturating_add(7)];
        let report = chain.process(&mut audio);
        assert_eq!(report.unaligned, 7);
        assert_eq!(audio.get(STAGE_FRAME..), Some(&[0.5; 7][..]));
    }

    #[test]
    fn what_was_played_reaches_only_a_running_echo_canceller() {
        let (mut chain, log) = chain(Backends::default());
        assert_eq!(chain.played(&frames(1)).unaligned, 0);
        assert!(lines(&log).is_empty());
        chain.configure(&stages(InputProfile::Voice));
        let report = chain.played(&frames(2));
        assert_eq!(
            lines(&log).iter().filter(|line| *line == "played").count(),
            2
        );
        assert_eq!(report.unaligned, 0);
    }
}
