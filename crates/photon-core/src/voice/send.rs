//! The voice settings as a call's microphone worker follows them.
//!
//! The call sets [`VoiceControl`] whenever the voice choices change; the worker's
//! [`VoiceProcessor`] notices on the next 20 ms frame and changes its chain then, so a change
//! is heard within a frame and never mid-frame.
//!
//! Decided 2026-12-21 (spec 020 T013): stereo music runs one chain per channel. The echo
//! path and the background differ between a stereo pair's microphones, so each side gets
//! its own echo canceller and suppressor rather than sharing one fed the fold.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_platform::call_encode::AudioTuning;
use photon_platform::voice::{
    NoVoiceBackends, STAGE_FRAME, STAGE_RATE, StageKind, VoiceBackends,
};
use photon_api::voice::{Encoding, VoicePrefs, VoiceStages};

use super::CallSounds;
use super::NoiseMeter;
use super::{CallTape, PlayedReference, TalkGate, UpstreamFinding, VoiceChain};

/// What the microphone sends, from the voice choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicVoice {
    pub stages: VoiceStages,
    /// Music is sent in stereo when the microphone is (spec 020 D5).
    pub music_stereo: bool,
    /// Push to talk: how long the microphone stays open after the key goes up. `None` while
    /// push to talk is off, and the microphone is always open.
    pub talk_release: Option<Duration>,
}

impl Default for MicVoice {
    fn default() -> Self {
        Self::from(&VoicePrefs::default())
    }
}

impl From<&VoicePrefs> for MicVoice {
    fn from(prefs: &VoicePrefs) -> Self {
        Self {
            stages: prefs.stages,
            music_stereo: prefs.music_stereo,
            talk_release: prefs
                .push_to_talk
                .on
                .then(|| Duration::from_millis(prefs.push_to_talk.release_delay.0)),
        }
    }
}

impl MicVoice {
    /// Whether the microphone is tuned for music, which the call's membership says so others
    /// can show a Music badge.
    #[must_use]
    pub const fn music(&self) -> bool {
        matches!(self.stages.encoding, Encoding::Music)
    }

    /// Whether a stereo microphone is sent in stereo rather than folded to mono.
    #[must_use]
    pub const fn stereo(&self) -> bool {
        self.music() && self.music_stereo
    }

    /// How the Opus encoder is tuned.
    #[must_use]
    pub const fn tuning(&self) -> AudioTuning {
        match self.stages.encoding {
            Encoding::Speech => AudioTuning::Voice,
            Encoding::Music => AudioTuning::Music,
        }
    }
}

struct Control {
    voice: MicVoice,
    backends: Arc<dyn VoiceBackends + Send + Sync>,
}

/// The voice settings one call's microphone follows. Shared by the call and its worker.
pub struct VoiceControl {
    state: Mutex<Control>,
    /// Bumped on every change, so the worker checks a number, not a lock, on each frame.
    version: AtomicU64,
    /// The push-to-talk key is held.
    held: AtomicBool,
    /// What is played into the call beside the voice.
    sounds: CallSounds,
    /// How quiet the microphone gets, after every stage.
    noise: NoiseMeter,
    /// What the speakers played, kept while echo cancellation runs.
    played: PlayedReference,
    /// The call's sound, for a recording.
    tape: Arc<CallTape>,
    /// What processes the microphone before Photon, as the platform last found it.
    upstream: Mutex<Option<UpstreamFinding>>,
    /// Told when `upstream` changes: the Voice page, which republishes.
    on_upstream: Mutex<Option<UpstreamListener>>,
}

/// Called when what is upstream of the microphone changes.
pub type UpstreamListener = Box<dyn Fn() + Send + Sync>;

impl std::fmt::Debug for VoiceControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceControl")
            .field("voice", &self.voice())
            .field("version", &self.version())
            .finish_non_exhaustive()
    }
}

impl Default for VoiceControl {
    fn default() -> Self {
        let voice = MicVoice::default();
        let played = PlayedReference::default();
        played.want(voice.stages.echo_cancel);
        Self {
            state: Mutex::new(Control {
                voice,
                backends: Arc::new(NoVoiceBackends),
            }),
            version: AtomicU64::new(0),
            held: AtomicBool::new(false),
            sounds: CallSounds::default(),
            noise: NoiseMeter::default(),
            played,
            tape: Arc::default(),
            upstream: Mutex::new(None),
            on_upstream: Mutex::new(None),
        }
    }
}

impl VoiceControl {
    /// Follow `voice` from the next frame.
    pub fn set(&self, voice: MicVoice) {
        let changed = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = state.voice != voice;
            state.voice = voice;
            changed
        };
        self.played.want(voice.stages.echo_cancel);
        if changed {
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    /// Make stages with `backends` from the next frame; the stages running now are dropped.
    pub fn set_backends(&self, backends: Arc<dyn VoiceBackends + Send + Sync>) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .backends = backends;
        self.version.fetch_add(1, Ordering::Release);
    }

    /// What the microphone follows now.
    #[must_use]
    pub fn voice(&self) -> MicVoice {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .voice
    }

    /// The push-to-talk key went down or up. The microphone follows from the next frame.
    pub fn hold_to_talk(&self, held: bool) {
        self.held.store(held, Ordering::Release);
    }

    /// Whether the push-to-talk key is held.
    #[must_use]
    pub fn held_to_talk(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    /// The sounds played into the call beside the voice.
    #[must_use]
    pub const fn sounds(&self) -> &CallSounds {
        &self.sounds
    }

    /// How quiet what the microphone sends gets.
    #[must_use]
    pub const fn noise(&self) -> &NoiseMeter {
        &self.noise
    }

    /// Where the playback thread offers what it plays, for the echo canceller.
    #[must_use]
    pub const fn played(&self) -> &PlayedReference {
        &self.played
    }

    /// Where the call's sound goes for a recording. What the microphone sends is offered here
    /// already; the playback thread offers what it plays.
    #[must_use]
    pub const fn tape(&self) -> &Arc<CallTape> {
        &self.tape
    }

    /// What the platform found processing the microphone before Photon (`None`: nothing).
    /// The Voice page hears of a change and turns Photon's own copies of those stages off.
    pub fn set_upstream(&self, finding: Option<UpstreamFinding>) {
        let changed = {
            let mut upstream = self.upstream.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = *upstream != finding;
            *upstream = finding;
            changed
        };
        if changed {
            tracing::info!(upstream = ?self.upstream(), "voice.upstream");
            if let Some(listener) = self
                .on_upstream
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
            {
                listener();
            }
        }
    }

    /// What processes the microphone before Photon, as last found.
    #[must_use]
    pub fn upstream(&self) -> Option<UpstreamFinding> {
        self.upstream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Call `listener` whenever what is upstream changes; it replaces the one before.
    pub fn on_upstream(&self, listener: UpstreamListener) {
        *self
            .on_upstream
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(listener);
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn current(&self) -> (MicVoice, Arc<dyn VoiceBackends + Send + Sync>) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (state.voice, Arc::clone(&state.backends))
    }
}

/// Runs the voice chain over the microphone's 20 ms frames, one chain per channel.
pub struct VoiceProcessor {
    control: Arc<VoiceControl>,
    /// The control's version the chains were set for; `None` before the first frame.
    seen: Option<u64>,
    voice: MicVoice,
    backends: Arc<dyn VoiceBackends + Send + Sync>,
    chains: Vec<VoiceChain>,
    /// Push to talk, after every other stage.
    talk: TalkGate,
    /// One channel's samples, reused between frames.
    side: Vec<f32>,
    /// What was played, as taken from the control, reused between frames.
    played_raw: Vec<f32>,
    /// What was played, mono at 48 kHz, short of a whole stage frame.
    far: Vec<f32>,
}

impl std::fmt::Debug for VoiceProcessor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceProcessor")
            .field("voice", &self.voice)
            .field("chains", &self.chains.len())
            .finish_non_exhaustive()
    }
}

impl VoiceProcessor {
    #[must_use]
    pub fn new(control: Arc<VoiceControl>) -> Self {
        Self {
            control,
            seen: None,
            voice: MicVoice::default(),
            backends: Arc::new(NoVoiceBackends),
            chains: Vec::new(),
            talk: TalkGate::default(),
            side: Vec::new(),
            played_raw: Vec::new(),
            far: Vec::new(),
        }
    }

    /// Catch up with the control: what the microphone follows from this frame.
    pub fn refresh(&mut self) -> MicVoice {
        let version = self.control.version();
        if self.seen != Some(version) {
            let (voice, backends) = self.control.current();
            if !Arc::ptr_eq(&backends, &self.backends) {
                self.backends = backends;
                self.chains.clear();
            }
            self.voice = voice;
            for chain in &mut self.chains {
                chain.configure(&voice.stages);
            }
            self.seen = Some(version);
        }
        self.voice
    }

    /// The stages running on the first channel, for the Voice page.
    #[must_use]
    pub fn running(&self) -> Vec<StageKind> {
        self.chains
            .first()
            .map(VoiceChain::running)
            .unwrap_or_default()
    }

    /// Run the chain over one frame of `channels` interleaved channels, in place, and silence
    /// it while push to talk is on and its key is up; what is played into the call goes out
    /// all the same. The chain runs all the same, so it is
    /// already tuned to the room when the key goes down.
    pub fn process(&mut self, interleaved: &mut [f32], channels: u16) {
        let channels = usize::from(channels.max(1));
        self.run_chains(interleaved, channels);
        // Before push to talk, whose silence would hide the noise under the next word.
        self.control.noise.hear(interleaved);
        let samples = interleaved.len().checked_div(channels).unwrap_or_default();
        let samples = u32::try_from(samples).unwrap_or(u32::MAX);
        self.talk.apply(
            interleaved,
            channels,
            Duration::from_secs(1)
                .saturating_mul(samples)
                .checked_div(STAGE_RATE)
                .unwrap_or_default(),
            self.voice.talk_release,
            self.control.held_to_talk(),
        );
        self.control.sounds.mix(interleaved, channels);
        // After every stage: a recording has what the others hear, and nothing they do not.
        self.control
            .tape()
            .offer_said(interleaved, STAGE_RATE, u16::try_from(channels).unwrap_or(1));
    }

    fn run_chains(&mut self, interleaved: &mut [f32], channels: usize) {
        while self.chains.len() < channels {
            let backends: Arc<dyn VoiceBackends + Send + Sync> = Arc::clone(&self.backends);
            let mut chain = VoiceChain::new(backends);
            chain.configure(&self.voice.stages);
            self.chains.push(chain);
        }
        self.chains.truncate(channels);
        if channels == 1 {
            if let Some(chain) = self.chains.first_mut() {
                chain.process(interleaved);
            }
            return;
        }
        for (channel, chain) in self.chains.iter_mut().enumerate() {
            self.side.clear();
            self.side
                .extend(interleaved.iter().skip(channel).step_by(channels).copied());
            chain.process(&mut self.side);
            for (sample, processed) in interleaved
                .iter_mut()
                .skip(channel)
                .step_by(channels)
                .zip(&self.side)
            {
                *sample = *processed;
            }
        }
    }

    /// Feed the echo cancellers what the speakers played since the last frame, as the
    /// playback thread offered it to the control. `resample` takes mono samples at the given
    /// rate to 48 kHz.
    pub fn hear_played(&mut self, resample: impl FnOnce(&[f32], u32) -> Vec<f32>) {
        self.played_raw.clear();
        let Some((rate, channels)) = self.control.played().take(&mut self.played_raw) else {
            return;
        };
        let channels = usize::from(channels.max(1));
        let mono: Vec<f32> = if channels == 1 {
            std::mem::take(&mut self.played_raw)
        } else {
            #[allow(
                clippy::cast_precision_loss,
                clippy::as_conversions,
                reason = "a channel count is far below f32's exact range"
            )]
            let share = 1.0 / channels as f32;
            self.played_raw
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() * share)
                .collect()
        };
        if rate == STAGE_RATE {
            self.far.extend_from_slice(&mono);
        } else {
            self.far.extend(resample(&mono, rate));
        }
        let whole = self.far.len().saturating_sub(self.far.len() % STAGE_FRAME);
        if whole > 0 {
            let far: Vec<f32> = self.far.drain(..whole).collect();
            self.played(&far);
        }
    }

    /// What was played to the speakers, mono at 48 kHz, for each echo canceller.
    pub fn played(&mut self, far: &[f32]) {
        for chain in &mut self.chains {
            chain.played(far);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use photon_platform::voice::{
        EchoCanceller, GainControl, HighPass, NoiseStrength, NoiseSuppressor, StageError,
    };
    use photon_api::voice::{InputProfile, VoiceEdit};

    use super::*;

    /// Backends whose only stage, the high-pass filter, adds `lift` to every sample.
    #[derive(Debug)]
    struct Lift {
        lift: f32,
        made: AtomicUsize,
    }

    struct Adds(f32);

    impl HighPass for Adds {
        fn filter(&mut self, frame: &mut [f32]) -> Result<(), StageError> {
            for sample in frame {
                *sample += self.0;
            }
            Ok(())
        }
    }

    impl VoiceBackends for Lift {
        fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError> {
            self.made.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(Adds(self.lift)))
        }

        fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError> {
            NoVoiceBackends.echo_canceller()
        }

        fn noise_suppressor(
            &self,
            strength: NoiseStrength,
        ) -> Result<Box<dyn NoiseSuppressor>, StageError> {
            NoVoiceBackends.noise_suppressor(strength)
        }

        fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError> {
            NoVoiceBackends.gain_control()
        }
    }

    fn lift(by: f32) -> Arc<Lift> {
        Arc::new(Lift {
            lift: by,
            made: AtomicUsize::new(0),
        })
    }

    fn only_high_pass() -> MicVoice {
        let prefs = VoicePrefs::default()
            .apply(VoiceEdit::Noise(photon_api::voice::NoiseSuppression::Off))
            .and_then(|prefs| prefs.apply(VoiceEdit::EchoCancel(false)))
            .and_then(|prefs| prefs.apply(VoiceEdit::AutoGain(false)))
            .and_then(|prefs| {
                prefs.apply(VoiceEdit::Sensitivity(photon_api::voice::Sensitivity::Off))
            });
        let Ok(prefs) = prefs else {
            panic!("the edits were refused");
        };
        MicVoice::from(&prefs)
    }

    #[test]
    fn music_is_stereo_only_when_allowed_and_tuned_for_music() {
        let music = MicVoice {
            stages: VoiceStages::of(InputProfile::MusicAndTeaching)
                .unwrap_or_else(|| panic!("music has its stages")),
            music_stereo: true,
            talk_release: None,
        };
        assert!(music.stereo());
        assert_eq!(music.tuning(), AudioTuning::Music);
        assert!(
            !MicVoice {
                music_stereo: false,
                ..music
            }
            .stereo()
        );
        let speech = MicVoice::default();
        assert!(!speech.stereo(), "speech is never stereo");
        assert_eq!(speech.tuning(), AudioTuning::Voice);
    }

    #[test]
    fn push_to_talk_silences_the_microphone_until_the_key_is_held() {
        let control = Arc::new(VoiceControl::default());
        control.set(MicVoice {
            talk_release: Some(Duration::ZERO),
            ..only_high_pass()
        });
        let mut processor = VoiceProcessor::new(Arc::clone(&control));
        let mut last = |held: bool| {
            control.hold_to_talk(held);
            processor.refresh();
            let mut frame = [0.5_f32; 960];
            processor.process(&mut frame, 1);
            frame[959]
        };
        assert!(last(false).abs() < 0.01, "the key is up");
        assert!((last(true) - 0.5).abs() < 0.01, "the key is down");
        assert!(last(false).abs() < 0.01, "let go");
    }

    #[test]
    fn noise_is_measured_after_the_stages_and_under_a_talk_key_that_is_up() {
        let control = Arc::new(VoiceControl::default());
        control.set_backends(lift(0.25));
        control.set(MicVoice {
            talk_release: Some(Duration::ZERO),
            ..only_high_pass()
        });
        let mut processor = VoiceProcessor::new(Arc::clone(&control));
        processor.refresh();
        processor.process(&mut [0.25_f32; 960], 1);
        let heard = control.noise().take().unwrap_or_default();
        assert!((heard - 0.25).abs() < 1e-3, "the square of a half: {heard}");
    }

    #[test]
    fn a_sound_played_into_the_call_goes_out_with_the_talk_key_up() {
        let control = Arc::new(VoiceControl::default());
        control.set(MicVoice {
            talk_release: Some(Duration::ZERO),
            ..only_high_pass()
        });
        let mut processor = VoiceProcessor::new(Arc::clone(&control));
        processor.refresh();
        processor.process(&mut [0.0_f32; 960], 1);
        control.sounds().play(
            &photon_platform::sound::SoundClip {
                sample_rate: STAGE_RATE,
                samples: vec![0.25; 960].into(),
            },
            1.0,
        );
        let mut frame = [0.5_f32; 960];
        processor.process(&mut frame, 1);
        assert!((frame[959] - 0.25).abs() < 0.01, "only the sound: {}", frame[959]);
    }

    #[test]
    fn each_channel_of_a_stereo_frame_runs_through_its_own_chain() {
        let control = Arc::new(VoiceControl::default());
        let backends = lift(0.5);
        let shared: Arc<dyn VoiceBackends + Send + Sync> = Arc::<Lift>::clone(&backends);
        control.set_backends(shared);
        control.set(only_high_pass());
        let mut processor = VoiceProcessor::new(Arc::clone(&control));
        assert_eq!(processor.refresh(), only_high_pass());
        let mut frame: Vec<f32> = (0..960)
            .map(|i| if i % 2 == 0 { 0.0 } else { 0.25 })
            .collect();
        processor.process(&mut frame, 2);
        assert_eq!(
            backends.made.load(Ordering::Relaxed),
            2,
            "one filter per side"
        );
        assert!(
            frame
                .iter()
                .step_by(2)
                .all(|sample| (*sample - 0.5).abs() < 1e-6)
        );
        assert!(
            frame
                .iter()
                .skip(1)
                .step_by(2)
                .all(|sample| (*sample - 0.75).abs() < 1e-6)
        );
        assert_eq!(processor.running(), [StageKind::HighPass]);
    }

    #[test]
    fn a_change_is_followed_from_the_next_refresh_and_new_backends_replace_the_stages() {
        let control = Arc::new(VoiceControl::default());
        let mut processor = VoiceProcessor::new(Arc::clone(&control));
        let mut frame = vec![0.0; 480];
        processor.refresh();
        processor.process(&mut frame, 1);
        assert!(processor.running().is_empty(), "nothing is built here yet");
        control.set_backends(lift(0.25));
        control.set(only_high_pass());
        let mut frame = vec![0.0; 480];
        processor.process(&mut frame, 1);
        assert!(
            frame.iter().all(|sample| *sample == 0.0),
            "not before a refresh"
        );
        processor.refresh();
        let mut frame = vec![0.0; 480];
        processor.process(&mut frame, 1);
        assert!(frame.iter().all(|sample| (*sample - 0.25).abs() < 1e-6));
        let mut off = only_high_pass();
        off.stages.high_pass = false;
        control.set(off);
        processor.refresh();
        assert!(processor.running().is_empty(), "turned off");
    }

    #[test]
    fn setting_the_same_voice_twice_is_not_a_change() {
        let control = VoiceControl::default();
        let before = control.version();
        control.set(MicVoice::default());
        assert_eq!(control.version(), before);
        control.set(only_high_pass());
        assert_eq!(control.version(), before.wrapping_add(1));
        assert_eq!(control.voice(), only_high_pass());
    }

    /// Backends whose only stage is an echo canceller that keeps what it was told was played.
    #[derive(Debug, Default)]
    struct Hears(Arc<Mutex<Vec<f32>>>);

    struct Heard(Arc<Mutex<Vec<f32>>>);

    impl EchoCanceller for Heard {
        fn played(&mut self, frame: &[f32]) -> Result<(), StageError> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(frame);
            Ok(())
        }

        fn cancel(&mut self, _frame: &mut [f32]) -> Result<(), StageError> {
            Ok(())
        }
    }

    impl VoiceBackends for Hears {
        fn high_pass(&self) -> Result<Box<dyn HighPass>, StageError> {
            NoVoiceBackends.high_pass()
        }

        fn echo_canceller(&self) -> Result<Box<dyn EchoCanceller>, StageError> {
            Ok(Box::new(Heard(Arc::clone(&self.0))))
        }

        fn noise_suppressor(
            &self,
            strength: NoiseStrength,
        ) -> Result<Box<dyn NoiseSuppressor>, StageError> {
            NoVoiceBackends.noise_suppressor(strength)
        }

        fn gain_control(&self) -> Result<Box<dyn GainControl>, StageError> {
            NoVoiceBackends.gain_control()
        }
    }

    #[test]
    fn what_the_speakers_played_reaches_the_echo_canceller_as_whole_mono_frames() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let control = Arc::new(VoiceControl::default());
        control.set_backends(Arc::new(Hears(Arc::clone(&heard))));
        assert!(
            control.played().wanted(),
            "echo cancellation is on by default"
        );
        let mut processor = VoiceProcessor::new(Arc::clone(&control));
        processor.refresh();
        processor.process(&mut [0.0; STAGE_FRAME], 1);

        // 1.5 stage frames of stereo, left 0.2 and right 0.4: one whole mono frame of 0.3
        // goes through, the half frame waits for the next.
        let stereo: Vec<f32> = (0..STAGE_FRAME * 3 / 2).flat_map(|_| [0.2, 0.4]).collect();
        control.played().offer(&stereo, STAGE_RATE, 2);
        processor.hear_played(|_, _| panic!("48 kHz needs no resampling"));
        let first = heard.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(first.len(), STAGE_FRAME);
        assert!(first.iter().all(|s| (s - 0.3).abs() < 1e-6));

        // Another output rate is resampled; with the half frame kept, a whole frame is due.
        control.played().offer(&[0.5; 10], 44_100, 1);
        processor.hear_played(|mono, rate| {
            assert_eq!((mono.len(), rate), (10, 44_100));
            vec![0.5; STAGE_FRAME / 2]
        });
        assert_eq!(
            heard.lock().unwrap_or_else(PoisonError::into_inner).len(),
            STAGE_FRAME * 2
        );
    }

    #[test]
    fn with_echo_cancellation_off_nothing_played_is_kept() {
        let control = VoiceControl::default();
        control.set(only_high_pass());
        control.played().offer(&[0.5; 4], STAGE_RATE, 1);
        assert_eq!(control.played().take(&mut Vec::new()), None);
    }
}
