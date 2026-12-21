//! What happens to the microphone before it is sent (spec 020): input profiles, the stages
//! each one turns on, and the person's preferences around them.
//!
//! A profile is a name for a set of stages. Picking a profile sets every stage; changing any
//! one stage afterwards makes the profile [`InputProfile::Custom`]. That rule lives here, as
//! plain functions, so every GUI and the core agree on it and it is tested once.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::ids::{Millis, Volume};

/// What the core offers for the microphone's processing.
pub trait VoiceApi: Sized {
    /// The Voice page and the call's microphone menu.
    fn voice(&self) -> &Observable<VoiceVm>;

    /// Apply one change, keep it, and publish it.
    ///
    /// # Errors
    /// [`VoiceEditError`] when the edit is refused (the preferences are then unchanged) or
    /// could not be saved (it still applies until the next start).
    fn edit_voice(&self, edit: VoiceEdit) -> Result<(), VoiceEditError>;

    /// Start or stop the mic test: the live level, and hearing the processed microphone.
    fn set_mic_test(&self, on: bool);
}

/// A level or a change of level in whole decibels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Decibels(pub i16);

/// A named set of stages, picked in one go. Discord calls these input profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputProfile {
    /// Speech, with the usual clean-up: the default.
    Voice,
    /// Speech, with the stronger (and costlier) noise suppression.
    VoiceIsolation,
    /// Everything that counts as noise to a voice call is kept: for musicians and voice
    /// tutors. Echo cancellation stays on unless turned off (spec 020 D3).
    MusicAndTeaching,
    /// The stages were changed one by one and match no named profile.
    Custom,
}

impl InputProfile {
    /// The profiles a person can pick, in the order a GUI lists them. [`Self::Custom`] is not
    /// among them: it is reached by changing a stage.
    pub const PICKABLE: [Self; 3] = [Self::Voice, Self::VoiceIsolation, Self::MusicAndTeaching];

    /// The profile's name, as the Voice page and the microphone menu say it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Voice => "Voice",
            Self::VoiceIsolation => "Voice isolation",
            Self::MusicAndTeaching => "Music and teaching",
            Self::Custom => "Custom",
        }
    }
}

/// How hard background noise is removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoiseSuppression {
    Off,
    /// The light engine (`RNNoise`): cheap, about 10 ms of delay. The default (D1).
    Standard,
    /// The heavy engine (`DeepFilterNet`): clearer, costlier, more delay.
    Strong {
        /// At most this much reduction, so some background is kept; `None` removes all it can.
        max_reduction: Option<Decibels>,
    },
}

/// When the microphone is let through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sensitivity {
    /// Always open: nothing is gated.
    Off,
    /// Open while someone is speaking, judged by the noise suppressor's voice detector or
    /// the level.
    Automatic,
    /// Open while the level is above this, in dBFS.
    Threshold(Decibels),
}

/// The lowest manual threshold a GUI offers, in dBFS.
pub const THRESHOLD_MIN: Decibels = Decibels(-100);
/// The highest manual threshold a GUI offers, in dBFS.
pub const THRESHOLD_MAX: Decibels = Decibels(0);
/// The largest "keep some background" limit a GUI offers.
pub const MAX_REDUCTION_LIMIT: Decibels = Decibels(100);

/// The stages between the microphone and the encoder, each on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VoiceStages {
    pub noise: NoiseSuppression,
    pub echo_cancel: bool,
    pub auto_gain: bool,
    /// Cuts rumble below the voice. Off for music, where it would cut an instrument's low end.
    pub high_pass: bool,
    pub sensitivity: Sensitivity,
    pub encoding: Encoding,
}

/// What the encoder is tuned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Encoding {
    Speech,
    /// Opus' audio mode, a higher bitrate, no discontinuous transmission, and stereo when
    /// [`VoicePrefs::music_stereo`] allows.
    Music,
}

impl VoiceStages {
    /// The stages a named profile sets; `None` for [`InputProfile::Custom`], which has none
    /// of its own.
    #[must_use]
    pub const fn of(profile: InputProfile) -> Option<Self> {
        let voice = VOICE_STAGES;
        match profile {
            InputProfile::Voice => Some(voice),
            InputProfile::VoiceIsolation => Some(Self {
                noise: NoiseSuppression::Strong {
                    max_reduction: None,
                },
                ..voice
            }),
            InputProfile::MusicAndTeaching => Some(Self {
                noise: NoiseSuppression::Off,
                echo_cancel: true,
                auto_gain: false,
                high_pass: false,
                sensitivity: Sensitivity::Off,
                encoding: Encoding::Music,
            }),
            InputProfile::Custom => None,
        }
    }

    /// The named profile these stages are, or [`InputProfile::Custom`].
    #[must_use]
    pub fn profile(&self) -> InputProfile {
        InputProfile::PICKABLE
            .into_iter()
            .find(|profile| Self::of(*profile).as_ref() == Some(self))
            .unwrap_or(InputProfile::Custom)
    }
}

/// The stages of [`InputProfile::Voice`], which is also the default.
const VOICE_STAGES: VoiceStages = VoiceStages {
    noise: NoiseSuppression::Standard,
    echo_cancel: true,
    auto_gain: true,
    high_pass: true,
    sensitivity: Sensitivity::Automatic,
    encoding: Encoding::Speech,
};

impl Default for VoiceStages {
    fn default() -> Self {
        VOICE_STAGES
    }
}

/// Everything the person chose about their microphone. Kept by the core across runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoicePrefs {
    pub stages: VoiceStages,
    pub input_volume: Volume,
    /// With [`Encoding::Music`], send stereo when the input is stereo (D5).
    pub music_stereo: bool,
    /// Turn Photon's echo cancellation off too when another program already processes the
    /// microphone (D4). Off by default: that program cannot hear what Photon plays.
    pub defer_echo_to_upstream: bool,
    /// On a phone, run Photon's own stages instead of the phone's voice processing (D8).
    pub app_processing_on_phone: bool,
    /// Microphones whose upstream processing the person chose to ignore ("Use Photon's
    /// anyway"), by [`crate::calls::CallDevice::id`].
    pub ignore_upstream_on: Vec<Arc<str>>,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        Self {
            stages: VoiceStages::default(),
            input_volume: Volume::new(Volume::MAX),
            music_stereo: true,
            defer_echo_to_upstream: false,
            app_processing_on_phone: false,
            ignore_upstream_on: Vec::new(),
        }
    }
}

impl VoicePrefs {
    /// The profile the current stages make.
    #[must_use]
    pub fn profile(&self) -> InputProfile {
        self.stages.profile()
    }

    /// These preferences with `edit` applied.
    ///
    /// # Errors
    /// [`VoiceEditError`] when the edit names [`InputProfile::Custom`] or a level out of
    /// range; the preferences are then unchanged.
    pub fn apply(mut self, edit: VoiceEdit) -> Result<Self, VoiceEditError> {
        match edit {
            VoiceEdit::Profile(profile) => {
                self.stages =
                    VoiceStages::of(profile).ok_or(VoiceEditError::CustomIsNotPickable)?;
            }
            VoiceEdit::Noise(noise) => {
                if let NoiseSuppression::Strong {
                    max_reduction: Some(limit),
                } = noise
                    && !(Decibels(0)..=MAX_REDUCTION_LIMIT).contains(&limit)
                {
                    return Err(VoiceEditError::MaxReductionOutOfRange { given: limit });
                }
                self.stages.noise = noise;
            }
            VoiceEdit::EchoCancel(on) => self.stages.echo_cancel = on,
            VoiceEdit::AutoGain(on) => self.stages.auto_gain = on,
            VoiceEdit::HighPass(on) => self.stages.high_pass = on,
            VoiceEdit::Sensitivity(sensitivity) => {
                if let Sensitivity::Threshold(level) = sensitivity
                    && !(THRESHOLD_MIN..=THRESHOLD_MAX).contains(&level)
                {
                    return Err(VoiceEditError::ThresholdOutOfRange { given: level });
                }
                self.stages.sensitivity = sensitivity;
            }
            VoiceEdit::Encoding(encoding) => self.stages.encoding = encoding,
            VoiceEdit::InputVolume(volume) => self.input_volume = volume,
            VoiceEdit::MusicStereo(on) => self.music_stereo = on,
            VoiceEdit::DeferEchoToUpstream(on) => self.defer_echo_to_upstream = on,
            VoiceEdit::AppProcessingOnPhone(on) => self.app_processing_on_phone = on,
            VoiceEdit::IgnoreUpstream { device, ignore } => {
                self.ignore_upstream_on.retain(|kept| *kept != device);
                if ignore {
                    self.ignore_upstream_on.push(device);
                    self.ignore_upstream_on.sort();
                }
            }
        }
        Ok(self)
    }
}

/// One change a person makes on the Voice page or the call's microphone menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEdit {
    Profile(InputProfile),
    Noise(NoiseSuppression),
    EchoCancel(bool),
    AutoGain(bool),
    HighPass(bool),
    Sensitivity(Sensitivity),
    Encoding(Encoding),
    InputVolume(Volume),
    MusicStereo(bool),
    DeferEchoToUpstream(bool),
    AppProcessingOnPhone(bool),
    /// "Use Photon's anyway" on `device`, or back to deferring.
    IgnoreUpstream {
        device: Arc<str>,
        ignore: bool,
    },
}

/// Why a [`VoiceEdit`] was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEditError {
    /// [`InputProfile::Custom`] is reached by changing a stage, not picked.
    CustomIsNotPickable,
    /// A manual threshold outside [`THRESHOLD_MIN`]..=[`THRESHOLD_MAX`].
    ThresholdOutOfRange { given: Decibels },
    /// A "keep some background" limit outside 0..=[`MAX_REDUCTION_LIMIT`].
    MaxReductionOutOfRange { given: Decibels },
    /// The edit applied but could not be saved.
    Save { reason: String },
}

impl fmt::Display for VoiceEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CustomIsNotPickable => {
                write!(
                    f,
                    "the custom profile comes from changing a setting, not picking it"
                )
            }
            Self::ThresholdOutOfRange { given } => write!(
                f,
                "a sensitivity of {} dB is outside {} to {} dB",
                given.0, THRESHOLD_MIN.0, THRESHOLD_MAX.0
            ),
            Self::MaxReductionOutOfRange { given } => write!(
                f,
                "a noise reduction limit of {} dB is outside 0 to {} dB",
                given.0, MAX_REDUCTION_LIMIT.0
            ),
            Self::Save { reason } => write!(f, "could not save the voice settings: {reason}"),
        }
    }
}

impl std::error::Error for VoiceEditError {}

/// Something outside Photon that already processes the microphone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Upstream {
    EasyEffects,
    /// A `PipeWire` filter chain, such as the `RNNoise` or `DeepFilterNet` plugins; `name` is
    /// its node's description.
    FilterChain {
        name: String,
    },
    NoiseTorch,
    /// The operating system's voice isolation (macOS) or the phone's voice processing.
    OsVoiceIsolation,
    /// Windows' Voice Focus or Studio Effects.
    OsVoiceFocus,
    /// Recognised as processed but by nothing named above; `name` is what the OS calls it.
    Named {
        name: String,
    },
}

impl fmt::Display for Upstream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EasyEffects => f.write_str("Easy Effects"),
            Self::FilterChain { name } | Self::Named { name } => f.write_str(name),
            Self::NoiseTorch => f.write_str("NoiseTorch"),
            Self::OsVoiceIsolation => f.write_str("the system's voice isolation"),
            Self::OsVoiceFocus => f.write_str("Windows Voice Focus"),
        }
    }
}

/// What the core found upstream of the chosen microphone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamVm {
    pub processor: Upstream,
    /// The delay it adds, where the OS reports it.
    pub latency: Option<Millis>,
    /// The person chose "Use Photon's anyway" for this microphone.
    pub ignored: bool,
}

/// The Voice page and the microphone menu, as the core publishes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceVm {
    pub prefs: VoicePrefs,
    /// The stages that actually run, after deferring to upstream processing.
    pub in_effect: VoiceStages,
    pub upstream: Option<UpstreamVm>,
    /// The delay the stages in effect add.
    pub added_delay: Millis,
    /// The live input level while the mic test or the Voice page is open, in dBFS.
    pub level: Option<Decibels>,
    /// A stage that failed and was bypassed for the rest of the call, said for the person.
    pub failed_stage: Option<String>,
    /// The mic test is running.
    pub testing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs_for(profile: InputProfile) -> VoicePrefs {
        VoicePrefs::default()
            .apply(VoiceEdit::Profile(profile))
            .unwrap_or_default()
    }

    #[test]
    fn each_profile_has_its_own_name() {
        let names = [
            InputProfile::Voice,
            InputProfile::VoiceIsolation,
            InputProfile::MusicAndTeaching,
            InputProfile::Custom,
        ]
        .map(InputProfile::label);
        assert_eq!(
            names,
            ["Voice", "Voice isolation", "Music and teaching", "Custom"]
        );
    }

    #[test]
    fn the_default_is_the_voice_profile() {
        let prefs = VoicePrefs::default();
        assert_eq!(prefs.profile(), InputProfile::Voice);
        assert_eq!(prefs.stages.noise, NoiseSuppression::Standard);
        assert!(prefs.stages.echo_cancel);
        assert!(prefs.stages.auto_gain);
        assert_eq!(prefs.stages.encoding, Encoding::Speech);
        assert!(prefs.music_stereo);
        assert!(!prefs.defer_echo_to_upstream);
        assert!(!prefs.app_processing_on_phone);
    }

    #[test]
    fn picking_a_profile_sets_every_stage_and_reads_back_as_that_profile() {
        for profile in InputProfile::PICKABLE {
            assert_eq!(prefs_for(profile).profile(), profile, "{profile:?}");
        }
    }

    #[test]
    fn music_and_teaching_keeps_what_voice_calls_noise_but_keeps_echo_cancel() {
        let stages = prefs_for(InputProfile::MusicAndTeaching).stages;
        assert_eq!(stages.noise, NoiseSuppression::Off);
        assert!(!stages.auto_gain);
        assert!(!stages.high_pass);
        assert_eq!(stages.sensitivity, Sensitivity::Off);
        assert_eq!(stages.encoding, Encoding::Music);
        assert!(stages.echo_cancel, "D3: on by default, with an opt-out");
    }

    #[test]
    fn voice_isolation_is_voice_with_strong_suppression() {
        let isolation = prefs_for(InputProfile::VoiceIsolation).stages;
        let voice = prefs_for(InputProfile::Voice).stages;
        assert_eq!(
            isolation.noise,
            NoiseSuppression::Strong {
                max_reduction: None
            }
        );
        assert_eq!(
            VoiceStages {
                noise: voice.noise,
                ..isolation
            },
            voice
        );
    }

    #[test]
    fn changing_one_stage_makes_the_profile_custom() {
        let edits = [
            VoiceEdit::EchoCancel(false),
            VoiceEdit::AutoGain(false),
            VoiceEdit::HighPass(false),
            VoiceEdit::Noise(NoiseSuppression::Off),
            VoiceEdit::Sensitivity(Sensitivity::Threshold(Decibels(-40))),
            VoiceEdit::Encoding(Encoding::Music),
        ];
        for edit in edits {
            let prefs = VoicePrefs::default().apply(edit.clone());
            assert_eq!(
                prefs.map(|prefs| prefs.profile()),
                Ok(InputProfile::Custom),
                "{edit:?}"
            );
        }
    }

    #[test]
    fn changing_a_stage_back_returns_to_the_named_profile() {
        let prefs = prefs_for(InputProfile::MusicAndTeaching)
            .apply(VoiceEdit::EchoCancel(false))
            .and_then(|prefs| prefs.apply(VoiceEdit::EchoCancel(true)));
        assert_eq!(
            prefs.map(|prefs| prefs.profile()),
            Ok(InputProfile::MusicAndTeaching)
        );
    }

    #[test]
    fn preferences_outside_the_stages_do_not_change_the_profile() {
        let edits = [
            VoiceEdit::InputVolume(Volume::new(40)),
            VoiceEdit::MusicStereo(false),
            VoiceEdit::DeferEchoToUpstream(true),
            VoiceEdit::AppProcessingOnPhone(true),
            VoiceEdit::IgnoreUpstream {
                device: "mic".into(),
                ignore: true,
            },
        ];
        for edit in edits {
            let prefs = VoicePrefs::default().apply(edit.clone());
            assert_eq!(
                prefs.map(|prefs| prefs.profile()),
                Ok(InputProfile::Voice),
                "{edit:?}"
            );
        }
    }

    #[test]
    fn custom_cannot_be_picked() {
        assert_eq!(
            VoicePrefs::default().apply(VoiceEdit::Profile(InputProfile::Custom)),
            Err(VoiceEditError::CustomIsNotPickable)
        );
    }

    #[test]
    fn a_threshold_outside_the_range_is_refused_and_one_at_either_end_is_kept() {
        for given in [Decibels(-101), Decibels(1)] {
            assert_eq!(
                VoicePrefs::default().apply(VoiceEdit::Sensitivity(Sensitivity::Threshold(given))),
                Err(VoiceEditError::ThresholdOutOfRange { given })
            );
        }
        for kept in [THRESHOLD_MIN, THRESHOLD_MAX] {
            let prefs =
                VoicePrefs::default().apply(VoiceEdit::Sensitivity(Sensitivity::Threshold(kept)));
            assert_eq!(
                prefs.map(|prefs| prefs.stages.sensitivity),
                Ok(Sensitivity::Threshold(kept))
            );
        }
    }

    #[test]
    fn a_background_limit_outside_the_range_is_refused_and_one_at_either_end_is_kept() {
        let strong = |limit| {
            VoiceEdit::Noise(NoiseSuppression::Strong {
                max_reduction: Some(limit),
            })
        };
        for given in [Decibels(-1), Decibels(101)] {
            assert_eq!(
                VoicePrefs::default().apply(strong(given)),
                Err(VoiceEditError::MaxReductionOutOfRange { given })
            );
        }
        for kept in [Decibels(0), MAX_REDUCTION_LIMIT] {
            assert!(
                VoicePrefs::default().apply(strong(kept)).is_ok(),
                "{kept:?}"
            );
        }
    }

    #[test]
    fn ignoring_upstream_is_kept_once_per_device_and_can_be_undone() {
        let mic: Arc<str> = "mic".into();
        let other: Arc<str> = "a-mic".into();
        let ignore = |device: &Arc<str>, ignore| VoiceEdit::IgnoreUpstream {
            device: Arc::clone(device),
            ignore,
        };
        let prefs = VoicePrefs::default()
            .apply(ignore(&mic, true))
            .and_then(|prefs| prefs.apply(ignore(&mic, true)))
            .and_then(|prefs| prefs.apply(ignore(&other, true)));
        assert_eq!(
            prefs.as_ref().map(|prefs| prefs.ignore_upstream_on.clone()),
            Ok(vec![other.clone(), mic.clone()])
        );
        let undone = prefs.and_then(|prefs| prefs.apply(ignore(&mic, false)));
        assert_eq!(
            undone.map(|prefs| prefs.ignore_upstream_on),
            Ok(vec![other])
        );
    }

    #[test]
    fn errors_say_what_was_wrong() {
        assert_eq!(
            VoiceEditError::ThresholdOutOfRange { given: Decibels(5) }.to_string(),
            "a sensitivity of 5 dB is outside -100 to 0 dB"
        );
        assert_eq!(
            VoiceEditError::MaxReductionOutOfRange {
                given: Decibels(120)
            }
            .to_string(),
            "a noise reduction limit of 120 dB is outside 0 to 100 dB"
        );
    }

    #[test]
    fn an_upstream_processor_reads_as_its_name() {
        assert_eq!(Upstream::EasyEffects.to_string(), "Easy Effects");
        assert_eq!(
            Upstream::FilterChain {
                name: "Noise Canceling source".into()
            }
            .to_string(),
            "Noise Canceling source"
        );
    }
}
