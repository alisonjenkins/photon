//! The Voice page and [`VoiceApi`](photon_api::voice::VoiceApi)'s state (spec 020): the input
//! profile, each processing stage, and the preferences around them.
//!
//! This page owns the voice choices: the settings screen and the call's microphone menu both
//! edit them here, and both read the one [`VoiceVm`] it publishes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_api::ids::{Millis, Volume};
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_api::voice::{
    Decibels, Encoding, InputProfile, NoiseSuppression, PushToTalk, RELEASE_DELAY_MAX, Sensitivity,
    THRESHOLD_MAX, THRESHOLD_MIN, TalkKey, VoiceEdit, VoiceEditError, VoicePrefs, VoiceStages,
    VoiceVm,
};
use photon_text::tr;
use serde::{Deserialize, Serialize};

use super::all_sound::{self, ALL_SOUND, KeptAllSound};
use crate::request_ui_wake;
use crate::settings::parse;
use crate::settings::transfer::Moved;
use crate::settings::{Setting, SettingsError, SettingsService};
use crate::voice::{MicVoice, UpstreamFinding, VoiceControl, in_effect, upstream_note};

/// The page's place in the list: just after Calls.
pub const PAGE: PageInfo = PageInfo {
    id: "voice",
    title: "Voice",
    group: PageGroup::Calls,
    order: 32,
};

const PROFILE: &str = "profile";
const NOISE: &str = "noise";
const BACKGROUND: &str = "background";
pub(super) const ECHO: &str = "echo";
const GAIN: &str = "gain";
const HIGH_PASS: &str = "high_pass";
const SENSITIVITY: &str = "sensitivity";
const THRESHOLD: &str = "threshold";
const ENCODING: &str = "encoding";
const STEREO: &str = "stereo";
const VOLUME: &str = "volume";
const DEFER_ECHO: &str = "defer_echo";
/// What processes the microphone before Photon, with "Use Photon's anyway".
const UPSTREAM: &str = "upstream";
const PHONE: &str = "phone";
const PUSH_TO_TALK: &str = "push_to_talk";
const TALK_KEY: &str = "talk_key";
const RELEASE_DELAY: &str = "release_delay";
/// The mic test's row and button.
pub const TEST: &str = "test";

/// The profiles as the page lists them, [`InputProfile::Custom`] last.
const PROFILES: [InputProfile; 4] = [
    InputProfile::Voice,
    InputProfile::VoiceIsolation,
    InputProfile::MusicAndTeaching,
    InputProfile::Custom,
];

/// Noise suppression as the file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SavedNoise {
    Off,
    #[default]
    Standard,
    Strong,
}

/// Sensitivity as the file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SavedSensitivity {
    Off,
    #[default]
    Automatic,
    Manual,
}

/// The encoder's tuning as the file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SavedEncoding {
    #[default]
    Speech,
    Music,
}

/// The push-to-talk key as the file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedTalkKey {
    #[default]
    RightCtrl,
    RightAlt,
    RightShift,
    Pause,
    F8,
    F9,
    F10,
    Backquote,
}

impl From<TalkKey> for SavedTalkKey {
    fn from(key: TalkKey) -> Self {
        match key {
            TalkKey::RightCtrl => Self::RightCtrl,
            TalkKey::RightAlt => Self::RightAlt,
            TalkKey::RightShift => Self::RightShift,
            TalkKey::Pause => Self::Pause,
            TalkKey::F8 => Self::F8,
            TalkKey::F9 => Self::F9,
            TalkKey::F10 => Self::F10,
            TalkKey::Backquote => Self::Backquote,
        }
    }
}

impl From<SavedTalkKey> for TalkKey {
    fn from(key: SavedTalkKey) -> Self {
        match key {
            SavedTalkKey::RightCtrl => Self::RightCtrl,
            SavedTalkKey::RightAlt => Self::RightAlt,
            SavedTalkKey::RightShift => Self::RightShift,
            SavedTalkKey::Pause => Self::Pause,
            SavedTalkKey::F8 => Self::F8,
            SavedTalkKey::F9 => Self::F9,
            SavedTalkKey::F10 => Self::F10,
            SavedTalkKey::Backquote => Self::Backquote,
        }
    }
}

/// The default manual threshold, about a quiet voice at arm's length.
const DEFAULT_THRESHOLD: i16 = -50;

/// The voice choices in their file. Flat, so a field added later reads as its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)] // A file of independent switches, one per field.
struct SavedVoice {
    noise: SavedNoise,
    /// The Strong limit in dB; `None` removes all it can.
    max_reduction: Option<i16>,
    echo_cancel: bool,
    auto_gain: bool,
    high_pass: bool,
    sensitivity: SavedSensitivity,
    /// Kept while another sensitivity is chosen, so going back to manual restores it.
    threshold: i16,
    encoding: SavedEncoding,
    input_volume: u8,
    music_stereo: bool,
    defer_echo_to_upstream: bool,
    app_processing_on_phone: bool,
    ignore_upstream_on: Vec<String>,
    push_to_talk: bool,
    talk_key: SavedTalkKey,
    /// In milliseconds.
    release_delay: u64,
}

impl Default for SavedVoice {
    fn default() -> Self {
        Self::from(&VoicePrefs::default())
    }
}

impl Setting for SavedVoice {
    const KEY: &'static str = "voice";
}

/// The voice choices travel to another computer, without the names of this one's microphones.
pub(crate) const fn moved() -> Moved {
    Moved::cleaned::<SavedVoice>(|bytes| {
        let voice = SavedVoice {
            ignore_upstream_on: Vec::new(),
            ..parse(bytes).ok()?
        };
        serde_json::to_value(voice).ok()
    })
}

impl From<&VoicePrefs> for SavedVoice {
    fn from(prefs: &VoicePrefs) -> Self {
        let stages = prefs.stages;
        let (noise, max_reduction) = match stages.noise {
            NoiseSuppression::Off => (SavedNoise::Off, None),
            NoiseSuppression::Standard => (SavedNoise::Standard, None),
            NoiseSuppression::Strong { max_reduction } => {
                (SavedNoise::Strong, max_reduction.map(|limit| limit.0))
            }
        };
        let (sensitivity, threshold) = match stages.sensitivity {
            Sensitivity::Off => (SavedSensitivity::Off, DEFAULT_THRESHOLD),
            Sensitivity::Automatic => (SavedSensitivity::Automatic, DEFAULT_THRESHOLD),
            Sensitivity::Threshold(level) => (SavedSensitivity::Manual, level.0),
        };
        Self {
            noise,
            max_reduction,
            echo_cancel: stages.echo_cancel,
            auto_gain: stages.auto_gain,
            high_pass: stages.high_pass,
            sensitivity,
            threshold,
            encoding: match stages.encoding {
                Encoding::Speech => SavedEncoding::Speech,
                Encoding::Music => SavedEncoding::Music,
            },
            input_volume: prefs.input_volume.percent(),
            music_stereo: prefs.music_stereo,
            defer_echo_to_upstream: prefs.defer_echo_to_upstream,
            app_processing_on_phone: prefs.app_processing_on_phone,
            ignore_upstream_on: prefs
                .ignore_upstream_on
                .iter()
                .map(ToString::to_string)
                .collect(),
            push_to_talk: prefs.push_to_talk.on,
            talk_key: prefs.push_to_talk.key.into(),
            release_delay: prefs.push_to_talk.release_delay.0,
        }
    }
}

impl SavedVoice {
    /// The preferences this file holds, with anything out of range brought back in.
    fn prefs(&self) -> VoicePrefs {
        let noise = match self.noise {
            SavedNoise::Off => NoiseSuppression::Off,
            SavedNoise::Standard => NoiseSuppression::Standard,
            SavedNoise::Strong => NoiseSuppression::Strong {
                max_reduction: self.max_reduction.map(|limit| {
                    Decibels(limit.clamp(0, photon_api::voice::MAX_REDUCTION_LIMIT.0))
                }),
            },
        };
        let sensitivity = match self.sensitivity {
            SavedSensitivity::Off => Sensitivity::Off,
            SavedSensitivity::Automatic => Sensitivity::Automatic,
            SavedSensitivity::Manual => Sensitivity::Threshold(Decibels(
                self.threshold.clamp(THRESHOLD_MIN.0, THRESHOLD_MAX.0),
            )),
        };
        let mut ignore_upstream_on: Vec<Arc<str>> = self
            .ignore_upstream_on
            .iter()
            .map(|device| Arc::from(device.as_str()))
            .collect();
        ignore_upstream_on.sort();
        ignore_upstream_on.dedup();
        VoicePrefs {
            stages: VoiceStages {
                noise,
                echo_cancel: self.echo_cancel,
                auto_gain: self.auto_gain,
                high_pass: self.high_pass,
                sensitivity,
                encoding: match self.encoding {
                    SavedEncoding::Speech => Encoding::Speech,
                    SavedEncoding::Music => Encoding::Music,
                },
            },
            input_volume: Volume::new(self.input_volume),
            music_stereo: self.music_stereo,
            defer_echo_to_upstream: self.defer_echo_to_upstream,
            app_processing_on_phone: self.app_processing_on_phone,
            ignore_upstream_on,
            push_to_talk: PushToTalk {
                on: self.push_to_talk,
                key: self.talk_key.into(),
                release_delay: Millis(self.release_delay).min(RELEASE_DELAY_MAX),
            },
        }
    }
}

/// The most delay `stages` may add (spec 020 SC-4): the noise suppressor is the only stage
/// that looks ahead.
#[must_use]
pub const fn added_delay(stages: &VoiceStages) -> Millis {
    match stages.noise {
        NoiseSuppression::Off => Millis(0),
        NoiseSuppression::Standard => Millis(10),
        NoiseSuppression::Strong { .. } => Millis(40),
    }
}

/// What the page publishes for `prefs`, given what the platform found upstream. The
/// push-to-talk key counts as up: a change of the voice choices lets it go.
fn vm_for(prefs: VoicePrefs, testing: bool, upstream: Option<&UpstreamFinding>) -> VoiceVm {
    let upstream = upstream.map(|finding| finding.vm(&prefs));
    let mut stages = in_effect(&prefs, upstream.as_ref());
    if prefs.push_to_talk.on {
        // The key says when the microphone is open, not the level.
        stages.sensitivity = Sensitivity::Off;
    }
    VoiceVm {
        in_effect: stages,
        added_delay: added_delay(&stages),
        prefs,
        upstream,
        level: None,
        failed_stage: None,
        testing,
        talking: false,
    }
}

/// The rows for `vm`.
#[must_use]
pub fn rows(vm: &VoiceVm) -> Vec<Row> {
    let prefs = &vm.prefs;
    let stages = prefs.stages;
    let profile = prefs.profile();
    let pickable = if profile == InputProfile::Custom {
        &PROFILES[..]
    } else {
        &InputProfile::PICKABLE[..]
    };
    let mut rows =
        vec![
        Row::choice(
            PROFILE,
            "Input profile",
            pickable.iter().map(|profile| profile.label()),
            pickable.iter().position(|candidate| *candidate == profile).unwrap_or_default(),
        )
        .hint(
            "Voice cleans up speech. Music and teaching keeps everything a voice call would \
             remove: held notes, breath, the room and an instrument's low end.",
        ),
        Row::choice(
            NOISE,
            "Noise suppression",
            ["Off", "Standard", "Strong"],
            match stages.noise {
                NoiseSuppression::Off => 0,
                NoiseSuppression::Standard => 1,
                NoiseSuppression::Strong { .. } => 2,
            },
        )
        .hint(tr!(
            "Standard is light on battery. Strong removes more and uses more. Adds up to {delay} ms.",
            delay = vm.added_delay.0
        )),
    ];
    if let Some(upstream) = &vm.upstream {
        rows.push(
            Row::toggle(UPSTREAM, "Use Photon's processing anyway", upstream.ignored)
                .hint(upstream_note(upstream, prefs)),
        );
    }
    rows.extend(talk_rows(prefs.push_to_talk));
    rows.extend(stage_rows(stages, prefs.music_stereo));
    rows.extend(preference_rows(prefs, vm.testing));
    rows
}

/// Push to talk, with its key and release delay while it is on.
fn talk_rows(talk: PushToTalk) -> Vec<Row> {
    let mut rows =
        vec![Row::toggle(PUSH_TO_TALK, "Push to talk", talk.on).hint(
            "In a call you are heard only while you hold a key, with Photon's window in front.",
        )];
    if talk.on {
        rows.push(Row::choice(
            TALK_KEY,
            "Key to hold",
            TalkKey::ALL.into_iter().map(TalkKey::label),
            TalkKey::ALL
                .iter()
                .position(|key| *key == talk.key)
                .unwrap_or_default(),
        ));
        rows.push(
            Row::number(
                RELEASE_DELAY,
                "Release delay (ms)",
                i64::try_from(talk.release_delay.0).unwrap_or(i64::MAX),
                0..=i64::try_from(RELEASE_DELAY_MAX.0).unwrap_or(i64::MAX),
            )
            .hint("How long you are still heard after letting go, so the last word is whole."),
        );
    }
    rows
}

/// The rows for each stage after noise suppression, some only while they apply.
fn stage_rows(stages: VoiceStages, music_stereo: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    if let NoiseSuppression::Strong { max_reduction } = stages.noise {
        rows.push(
            Row::number(
                BACKGROUND,
                "Keep some background (most dB removed)",
                max_reduction.map_or(0, |limit| i64::from(limit.0)),
                0..=i64::from(photon_api::voice::MAX_REDUCTION_LIMIT.0),
            )
            .hint("0 removes all it can. A lower number keeps more of the room."),
        );
    }
    rows.push(
        Row::toggle(ECHO, "Echo cancellation", stages.echo_cancel)
            .hint("Stops others hearing themselves when you use speakers."),
    );
    rows.push(
        Row::toggle(GAIN, "Automatic gain", stages.auto_gain)
            .hint("Lifts a quiet microphone. Off for music, where it would flatten loud and soft."),
    );
    rows.push(
        Row::toggle(HIGH_PASS, "Low cut", stages.high_pass)
            .hint("Cuts rumble below the voice. Off for music, where it would cut the low end."),
    );
    rows.push(Row::choice(
        SENSITIVITY,
        "Input sensitivity",
        ["Always on", "Automatic", "Manual"],
        match stages.sensitivity {
            Sensitivity::Off => 0,
            Sensitivity::Automatic => 1,
            Sensitivity::Threshold(_) => 2,
        },
    ));
    if let Sensitivity::Threshold(level) = stages.sensitivity {
        rows.push(Row::number(
            THRESHOLD,
            "Open above (dBFS)",
            i64::from(level.0),
            i64::from(THRESHOLD_MIN.0)..=i64::from(THRESHOLD_MAX.0),
        ));
    }
    rows.push(
        Row::choice(
            ENCODING,
            "Tuned for",
            ["Speech", "Music"],
            match stages.encoding {
                Encoding::Speech => 0,
                Encoding::Music => 1,
            },
        )
        .hint("Music sends more detail and never drops quiet passages."),
    );
    if stages.encoding == Encoding::Music {
        rows.push(
            Row::toggle(STEREO, "Send stereo", music_stereo)
                .hint("When the microphone or interface is stereo."),
        );
    }
    rows
}

/// The rows for what is not a stage: volume, deferring, phones and the mic test.
fn preference_rows(prefs: &VoicePrefs, testing: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    rows.push(Row::number(
        VOLUME,
        "Input volume (%)",
        i64::from(prefs.input_volume.percent()),
        0..=i64::from(Volume::MAX),
    ));
    rows.push(
        Row::toggle(
            DEFER_ECHO,
            "Leave echo cancellation to other apps",
            prefs.defer_echo_to_upstream,
        )
        .hint(
            "When another app such as Easy Effects already processes the microphone, Photon \
             turns its own processing off. Echo cancellation stays on unless this is on, \
             because the other app cannot hear what Photon plays.",
        ),
    );
    if cfg!(any(target_os = "android", target_os = "ios")) {
        rows.push(Row::toggle(
            PHONE,
            "Use Photon's processing instead of the phone's",
            prefs.app_processing_on_phone,
        ));
    }
    rows.push(
        Row::note(TEST, "Mic test")
            .hint("Hear yourself as others will.")
            .action(TEST, if testing { "Stop" } else { "Test" }),
    );
    rows
}

/// The edit a page row means, given the preferences it was drawn from. `Ok(None)` is the
/// mic test button.
fn voice_edit(
    prefs: &VoicePrefs,
    upstream: Option<&UpstreamFinding>,
    row: &str,
    edit: &Edit,
) -> Result<Option<VoiceEdit>, ()> {
    let stages = prefs.stages;
    let edit = match (row, edit) {
        (PROFILE, Edit::Choose(index)) => VoiceEdit::Profile(*PROFILES.get(*index).ok_or(())?),
        (NOISE, Edit::Choose(0)) => VoiceEdit::Noise(NoiseSuppression::Off),
        (NOISE, Edit::Choose(1)) => VoiceEdit::Noise(NoiseSuppression::Standard),
        (NOISE, Edit::Choose(2)) => VoiceEdit::Noise(NoiseSuppression::Strong {
            max_reduction: None,
        }),
        (BACKGROUND, Edit::Number(value)) => VoiceEdit::Noise(NoiseSuppression::Strong {
            max_reduction: match i16::try_from(*value) {
                Ok(0) => None,
                Ok(limit) => Some(Decibels(limit)),
                Err(_) => return Err(()),
            },
        }),
        (ECHO, Edit::Toggle(on)) => VoiceEdit::EchoCancel(*on),
        (GAIN, Edit::Toggle(on)) => VoiceEdit::AutoGain(*on),
        (HIGH_PASS, Edit::Toggle(on)) => VoiceEdit::HighPass(*on),
        (SENSITIVITY, Edit::Choose(0)) => VoiceEdit::Sensitivity(Sensitivity::Off),
        (SENSITIVITY, Edit::Choose(1)) => VoiceEdit::Sensitivity(Sensitivity::Automatic),
        (SENSITIVITY, Edit::Choose(2)) => {
            VoiceEdit::Sensitivity(Sensitivity::Threshold(match stages.sensitivity {
                Sensitivity::Threshold(level) => level,
                Sensitivity::Off | Sensitivity::Automatic => Decibels(DEFAULT_THRESHOLD),
            }))
        }
        (THRESHOLD, Edit::Number(value)) => VoiceEdit::Sensitivity(Sensitivity::Threshold(
            Decibels(i16::try_from(*value).map_err(|_| ())?),
        )),
        (ENCODING, Edit::Choose(0)) => VoiceEdit::Encoding(Encoding::Speech),
        (ENCODING, Edit::Choose(1)) => VoiceEdit::Encoding(Encoding::Music),
        (STEREO, Edit::Toggle(on)) => VoiceEdit::MusicStereo(*on),
        (VOLUME, Edit::Number(value)) => VoiceEdit::InputVolume(Volume::new(
            u8::try_from((*value).clamp(0, 100)).map_err(|_| ())?,
        )),
        (DEFER_ECHO, Edit::Toggle(on)) => VoiceEdit::DeferEchoToUpstream(*on),
        (UPSTREAM, Edit::Toggle(on)) => VoiceEdit::IgnoreUpstream {
            device: Arc::clone(&upstream.ok_or(())?.device),
            ignore: *on,
        },
        (PHONE, Edit::Toggle(on)) => VoiceEdit::AppProcessingOnPhone(*on),
        (PUSH_TO_TALK, Edit::Toggle(on)) => VoiceEdit::PushToTalk(*on),
        (TALK_KEY, Edit::Choose(index)) => VoiceEdit::TalkKey(*TalkKey::ALL.get(*index).ok_or(())?),
        (RELEASE_DELAY, Edit::Number(value)) => {
            VoiceEdit::ReleaseDelay(Millis(u64::try_from(*value).map_err(|_| ())?))
        }
        (TEST, Edit::Action(TEST)) => return Ok(None),
        _ => return Err(()),
    };
    Ok(Some(edit))
}

/// Keeps the voice choices, publishes [`VoiceVm`] and shows the Voice page.
#[derive(Debug)]
pub struct VoicePage {
    settings: Mutex<Arc<SettingsService>>,
    vm: Observable<VoiceVm>,
    /// What every call's microphone follows; set with each publish.
    control: Arc<VoiceControl>,
    /// Held across read, apply, save and publish, so two edits cannot interleave.
    edit_lock: Mutex<()>,
    /// Whether the platform can hear what other apps play.
    hears_all: AtomicBool,
}

impl VoicePage {
    /// The page, shown at once in `settings` with the choices kept there.
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<SavedVoice>();
        settings.keep::<KeptAllSound>();
        let prefs = settings.value::<SavedVoice>().unwrap_or_default().prefs();
        let control = Arc::new(VoiceControl::default());
        control.set(MicVoice::from(&prefs));
        let page = Self {
            vm: Observable::new(vm_for(prefs, false, None), request_ui_wake),
            control,
            settings: Mutex::new(settings),
            edit_lock: Mutex::new(()),
            hears_all: AtomicBool::new(false),
        };
        page.show();
        page
    }

    /// Keep the choices in `settings`, and show the page there, from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        settings.keep::<SavedVoice>();
        settings.keep::<KeptAllSound>();
        let prefs = settings.value::<SavedVoice>().unwrap_or_default().prefs();
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        let testing = self.vm.snapshot().testing;
        self.publish(vm_for(prefs, testing, self.control.upstream().as_ref()));
        self.show();
    }

    /// See [`photon_api::voice::VoiceApi::voice`].
    #[must_use]
    pub const fn vm(&self) -> &Observable<VoiceVm> {
        &self.vm
    }

    /// What every call's microphone follows: the choices as last published.
    #[must_use]
    pub const fn control(&self) -> &Arc<VoiceControl> {
        &self.control
    }

    /// Publish `vm` and point the microphones at the stages in effect.
    fn publish(&self, vm: VoiceVm) {
        self.control.set(MicVoice {
            stages: vm.in_effect,
            ..MicVoice::from(&vm.prefs)
        });
        self.control.hold_to_talk(vm.talking);
        self.vm.publish(vm);
    }

    /// Republish whenever the platform finds something new upstream of the microphone.
    pub fn follow_upstream(self: &Arc<Self>) {
        let page = Arc::downgrade(self);
        self.control.on_upstream(Box::new(move || {
            if let Some(page) = page.upgrade() {
                page.upstream_changed();
            }
        }));
    }

    /// What is upstream of the microphone changed: publish what is in effect now.
    pub fn upstream_changed(&self) {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let vm = self.vm.snapshot();
        let (prefs, testing) = (vm.prefs.clone(), vm.testing);
        drop(vm);
        self.publish(vm_for(prefs, testing, self.control.upstream().as_ref()));
        self.show();
    }

    /// See [`photon_api::voice::VoiceApi::edit_voice`].
    ///
    /// # Errors
    /// [`VoiceEditError`].
    pub fn edit_voice(&self, edit: VoiceEdit) -> Result<(), VoiceEditError> {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = self.vm.snapshot();
        let prefs = before.prefs.clone().apply(edit)?;
        if prefs == before.prefs {
            return Ok(());
        }
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let saved = settings.set(&SavedVoice::from(&prefs));
        self.publish(vm_for(
            prefs,
            before.testing,
            self.control.upstream().as_ref(),
        ));
        drop(before);
        self.show();
        saved.map(|_| ()).map_err(|error| save_error(&error))
    }

    /// See [`photon_api::voice::VoiceApi::set_mic_test`].
    pub fn set_mic_test(&self, on: bool) {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let vm = self.vm.snapshot();
        if vm.testing == on {
            return;
        }
        let mut next = VoiceVm::clone(&vm);
        drop(vm);
        next.testing = on;
        tracing::info!(on, "voice.mic_test");
        self.publish(next);
        self.show();
    }

    /// See [`photon_api::voice::VoiceApi::push_to_talk`].
    pub fn push_to_talk(&self, held: bool) {
        let _edit = self
            .edit_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let vm = self.vm.snapshot();
        let talking = held && vm.prefs.push_to_talk.on;
        if vm.talking == talking {
            return;
        }
        let mut next = VoiceVm::clone(&vm);
        drop(vm);
        next.talking = talking;
        // Not through `publish`: only the key changed, and the microphone hears it first.
        self.control.hold_to_talk(talking);
        self.vm.publish(next);
    }

    /// Applies a settings-screen `edit` to `row`.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] for a row or edit the page does not take,
    /// [`SettingsEditError::Refused`] for a value out of range, and
    /// [`SettingsEditError::Save`] when the choice could not be kept.
    pub fn edit(&self, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        if let (ALL_SOUND, Edit::Toggle(cancel)) = (row, edit)
            && self.hears_all.load(Ordering::Relaxed)
        {
            return self.cancel_all_sound(*cancel);
        }
        let prefs = self.vm.snapshot().prefs.clone();
        let testing = self.vm.snapshot().testing;
        match voice_edit(&prefs, self.control.upstream().as_ref(), row, edit) {
            Err(()) => Err(SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: row.to_owned(),
            }),
            Ok(None) => {
                self.set_mic_test(!testing);
                Ok(())
            }
            Ok(Some(edit)) => self.edit_voice(edit).map_err(|error| match error {
                VoiceEditError::Save { reason } => SettingsEditError::Save {
                    page: PAGE.id.to_owned(),
                    reason,
                },
                refused @ (VoiceEditError::CustomIsNotPickable
                | VoiceEditError::ThresholdOutOfRange { .. }
                | VoiceEditError::MaxReductionOutOfRange { .. }
                | VoiceEditError::ReleaseDelayOutOfRange { .. }) => SettingsEditError::Refused {
                    page: PAGE.id.to_owned(),
                    reason: refused.to_string(),
                },
            }),
        }
    }

    /// The platform can hear what other apps play: offer to cancel that too.
    pub(crate) fn offer_all_sound(&self) {
        self.hears_all.store(true, Ordering::Relaxed);
        self.show();
    }

    fn cancel_all_sound(&self, cancel: bool) -> Result<(), SettingsEditError> {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let saved = settings.set(&KeptAllSound { cancel });
        self.show();
        saved.map(|_| ()).map_err(|error| SettingsEditError::Save {
            page: PAGE.id.to_owned(),
            reason: error.to_string(),
        })
    }

    fn show(&self) {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let vm = self.vm.snapshot();
        let mut rows = rows(&vm);
        if self.hears_all.load(Ordering::Relaxed) {
            let cancel = all_sound::kept(&settings);
            self.control.played().want_all(cancel);
            if vm.prefs.stages.echo_cancel {
                all_sound::add_row(&mut rows, cancel);
            }
        }
        drop(vm);
        settings.show(Page { info: PAGE, rows });
    }
}

fn save_error(error: &SettingsError) -> VoiceEditError {
    VoiceEditError::Save {
        reason: error.to_string(),
    }
}

#[cfg(test)]
#[allow(
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;
    use crate::settings::parse;

    fn page() -> VoicePage {
        VoicePage::new(Arc::new(SettingsService::in_memory(|| {})))
    }

    fn row_ids(page: &VoicePage) -> Vec<&'static str> {
        rows(&page.vm().snapshot())
            .iter()
            .map(|row| row.id)
            .collect()
    }

    #[test]
    fn games_and_music_are_cancelled_too_only_where_offered_and_with_echo_cancellation() {
        let settings = Arc::new(SettingsService::in_memory(|| {}));
        let page = VoicePage::new(Arc::clone(&settings));
        let on = Edit::Toggle(true);
        let shown = || {
            let vm = settings.vm().snapshot();
            let found = vm.pages.iter().find(|page| page.info.id == PAGE.id);
            found.is_some_and(|page| page.rows.iter().any(|row| row.id == ALL_SOUND))
        };
        assert!(!shown() && page.edit(ALL_SOUND, &on).is_err());

        page.offer_all_sound();
        assert!(shown());
        let told = Arc::new(Mutex::new(Vec::new()));
        let tell = Arc::clone(&told);
        page.control()
            .played()
            .follow_all(Some(Box::new(move |all| {
                tell.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(all);
            })));
        assert!(page.edit(ALL_SOUND, &on).is_ok());
        assert!(page.edit(ECHO, &Edit::Toggle(false)).is_ok());
        assert!(!shown(), "there is no echo cancellation to add to");
        assert!(page.edit(ECHO, &on).is_ok());
        let told = told.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(told, [true, false, true], "the choice is kept");
    }

    #[test]
    fn every_profile_and_preference_round_trips_through_the_file() {
        for profile in InputProfile::PICKABLE {
            let prefs = VoicePrefs::default()
                .apply(VoiceEdit::Profile(profile))
                .and_then(|prefs| prefs.apply(VoiceEdit::MusicStereo(false)))
                .and_then(|prefs| prefs.apply(VoiceEdit::InputVolume(Volume::new(30))))
                .and_then(|prefs| {
                    prefs.apply(VoiceEdit::IgnoreUpstream {
                        device: "mic".into(),
                        ignore: true,
                    })
                });
            let Ok(prefs) = prefs else {
                panic!("{profile:?} was refused");
            };
            assert_eq!(SavedVoice::from(&prefs).prefs(), prefs, "{profile:?}");
        }
        let custom = VoicePrefs::default().apply(VoiceEdit::Sensitivity(Sensitivity::Threshold(
            Decibels(-33),
        )));
        let Ok(custom) = custom else {
            panic!("a manual threshold was refused");
        };
        assert_eq!(SavedVoice::from(&custom).prefs(), custom);
    }

    #[test]
    fn a_hand_edited_file_is_brought_back_in_range() {
        let saved = parse::<SavedVoice>(
            br#"{"noise":"strong","max_reduction":500,"sensitivity":"manual","threshold":20}"#,
        );
        let Ok(saved) = saved else {
            panic!("the file did not parse");
        };
        let stages = saved.prefs().stages;
        assert_eq!(
            stages.noise,
            NoiseSuppression::Strong {
                max_reduction: Some(photon_api::voice::MAX_REDUCTION_LIMIT)
            }
        );
        assert_eq!(stages.sensitivity, Sensitivity::Threshold(THRESHOLD_MAX));
    }

    #[test]
    fn a_missing_file_field_keeps_the_voice_default() {
        let saved = parse::<SavedVoice>(br#"{"auto_gain":false}"#);
        assert_eq!(
            saved.ok().map(|saved| saved.prefs().profile()),
            Some(InputProfile::Custom)
        );
        assert_eq!(SavedVoice::KEY, "voice");
    }

    #[test]
    fn the_page_shows_only_the_rows_that_apply() {
        let page = page();
        let ids = row_ids(&page);
        assert!(!ids.contains(&BACKGROUND) && !ids.contains(&THRESHOLD) && !ids.contains(&STEREO));
        assert_eq!(page.edit(NOISE, &Edit::Choose(2)), Ok(()));
        assert_eq!(page.edit(SENSITIVITY, &Edit::Choose(2)), Ok(()));
        assert_eq!(page.edit(ENCODING, &Edit::Choose(1)), Ok(()));
        let ids = row_ids(&page);
        assert!(ids.contains(&BACKGROUND) && ids.contains(&THRESHOLD) && ids.contains(&STEREO));
    }

    #[test]
    fn the_page_always_has_volume_echo_deferral_and_the_mic_test() {
        let ids = row_ids(&page());
        assert!(ids.contains(&VOLUME) && ids.contains(&DEFER_ECHO) && ids.contains(&TEST));
    }

    #[test]
    fn the_noise_row_picks_each_suppressor() {
        let page = page();
        assert_eq!(page.edit(NOISE, &Edit::Choose(2)), Ok(()));
        assert_eq!(page.edit(NOISE, &Edit::Choose(0)), Ok(()));
        assert_eq!(
            page.vm().snapshot().prefs.stages.noise,
            NoiseSuppression::Off
        );
        assert_eq!(page.edit(NOISE, &Edit::Choose(1)), Ok(()));
        assert_eq!(
            page.vm().snapshot().prefs.stages.noise,
            NoiseSuppression::Standard
        );
    }

    #[test]
    fn each_row_means_its_own_edit() {
        let prefs = VoicePrefs::default();
        let cases = [
            (ECHO, Edit::Toggle(false), VoiceEdit::EchoCancel(false)),
            (GAIN, Edit::Toggle(false), VoiceEdit::AutoGain(false)),
            (HIGH_PASS, Edit::Toggle(false), VoiceEdit::HighPass(false)),
            (
                SENSITIVITY,
                Edit::Choose(0),
                VoiceEdit::Sensitivity(Sensitivity::Off),
            ),
            (
                SENSITIVITY,
                Edit::Choose(1),
                VoiceEdit::Sensitivity(Sensitivity::Automatic),
            ),
            (
                ENCODING,
                Edit::Choose(0),
                VoiceEdit::Encoding(Encoding::Speech),
            ),
            (
                ENCODING,
                Edit::Choose(1),
                VoiceEdit::Encoding(Encoding::Music),
            ),
            (STEREO, Edit::Toggle(false), VoiceEdit::MusicStereo(false)),
            (
                VOLUME,
                Edit::Number(40),
                VoiceEdit::InputVolume(Volume::new(40)),
            ),
            (
                VOLUME,
                Edit::Number(400),
                VoiceEdit::InputVolume(Volume::new(100)),
            ),
            (
                DEFER_ECHO,
                Edit::Toggle(true),
                VoiceEdit::DeferEchoToUpstream(true),
            ),
            (
                PHONE,
                Edit::Toggle(true),
                VoiceEdit::AppProcessingOnPhone(true),
            ),
        ];
        for (row, edit, expected) in cases {
            assert_eq!(
                voice_edit(&prefs, None, row, &edit),
                Ok(Some(expected)),
                "{row}"
            );
        }
        assert_eq!(
            voice_edit(&prefs, None, TEST, &Edit::Action(TEST)),
            Ok(None)
        );
        assert_eq!(voice_edit(&prefs, None, ECHO, &Edit::Choose(0)), Err(()));
    }

    #[test]
    fn the_microphones_follow_each_change() {
        let page = page();
        assert_eq!(page.control().voice(), MicVoice::default());
        assert_eq!(page.edit(ENCODING, &Edit::Choose(1)), Ok(()));
        assert_eq!(
            page.control().voice(),
            MicVoice::from(&page.vm().snapshot().prefs)
        );
        assert!(page.control().voice().stereo());
    }

    #[test]
    fn push_to_talk_shows_its_key_and_delay_only_while_on_and_keeps_them() {
        let settings = Arc::new(SettingsService::in_memory(|| {}));
        let page = VoicePage::new(Arc::clone(&settings));
        let ids = row_ids(&page);
        assert!(ids.contains(&PUSH_TO_TALK));
        assert!(!ids.contains(&TALK_KEY) && !ids.contains(&RELEASE_DELAY));

        assert_eq!(page.edit(PUSH_TO_TALK, &Edit::Toggle(true)), Ok(()));
        let ids = row_ids(&page);
        assert!(ids.contains(&TALK_KEY) && ids.contains(&RELEASE_DELAY));
        assert_eq!(page.edit(TALK_KEY, &Edit::Choose(5)), Ok(()));
        assert_eq!(page.edit(RELEASE_DELAY, &Edit::Number(350)), Ok(()));
        let kept = PushToTalk {
            on: true,
            key: TalkKey::F9,
            release_delay: Millis(350),
        };
        assert_eq!(page.vm().snapshot().prefs.push_to_talk, kept);
        assert_eq!(
            VoicePage::new(settings).vm().snapshot().prefs.push_to_talk,
            kept,
            "the next start has them too"
        );
        assert!(page.edit(RELEASE_DELAY, &Edit::Number(-1)).is_err());
        assert!(page.edit(TALK_KEY, &Edit::Choose(99)).is_err());
    }

    #[test]
    fn every_talk_key_round_trips_through_the_file() {
        for key in TalkKey::ALL {
            assert_eq!(TalkKey::from(SavedTalkKey::from(key)), key);
        }
        let saved = parse::<SavedVoice>(br#"{"push_to_talk":true,"release_delay":99999}"#);
        assert_eq!(
            saved.ok().map(|saved| saved.prefs().push_to_talk),
            Some(PushToTalk {
                on: true,
                key: TalkKey::RightCtrl,
                release_delay: RELEASE_DELAY_MAX
            })
        );
    }

    #[test]
    fn the_key_opens_the_microphone_only_while_push_to_talk_is_on() {
        let page = page();
        page.push_to_talk(true);
        assert!(!page.vm().snapshot().talking && !page.control().held_to_talk());
        assert_eq!(page.control().voice().talk_release, None);

        assert_eq!(page.edit(PUSH_TO_TALK, &Edit::Toggle(true)), Ok(()));
        assert_eq!(
            page.control().voice().talk_release,
            Some(std::time::Duration::from_millis(200))
        );
        assert_eq!(
            page.control().voice().stages.sensitivity,
            Sensitivity::Off,
            "the key opens the microphone, not the level"
        );
        page.push_to_talk(true);
        assert!(page.vm().snapshot().talking && page.control().held_to_talk());
        page.push_to_talk(false);
        assert!(!page.vm().snapshot().talking && !page.control().held_to_talk());

        page.push_to_talk(true);
        assert_eq!(page.edit(PUSH_TO_TALK, &Edit::Toggle(false)), Ok(()));
        assert!(!page.vm().snapshot().talking && !page.control().held_to_talk());
        assert_eq!(
            page.control().voice().stages.sensitivity,
            Sensitivity::Automatic
        );
    }

    #[test]
    fn custom_is_listed_only_while_it_is_the_profile() {
        let page = page();
        let options = |page: &VoicePage| match &rows(&page.vm().snapshot())[0].control {
            photon_api::settings::Control::Choice { options, selected } => {
                (options.len(), *selected)
            }
            other => panic!("the profile row is {other:?}"),
        };
        assert_eq!(options(&page), (3, 0));
        assert_eq!(page.edit(GAIN, &Edit::Toggle(false)), Ok(()));
        assert_eq!(options(&page), (4, 3));
        assert_eq!(page.edit(PROFILE, &Edit::Choose(2)), Ok(()));
        assert_eq!(
            page.vm().snapshot().prefs.profile(),
            InputProfile::MusicAndTeaching
        );
    }

    #[test]
    fn the_background_limit_of_zero_means_no_limit() {
        let page = page();
        assert_eq!(page.edit(BACKGROUND, &Edit::Number(12)), Ok(()));
        assert_eq!(
            page.vm().snapshot().prefs.stages.noise,
            NoiseSuppression::Strong {
                max_reduction: Some(Decibels(12))
            }
        );
        assert_eq!(page.edit(BACKGROUND, &Edit::Number(0)), Ok(()));
        assert_eq!(
            page.vm().snapshot().prefs.stages.noise,
            NoiseSuppression::Strong {
                max_reduction: None
            }
        );
    }

    #[test]
    fn going_back_to_manual_sensitivity_keeps_the_last_threshold() {
        let page = page();
        assert_eq!(page.edit(SENSITIVITY, &Edit::Choose(2)), Ok(()));
        assert_eq!(page.edit(THRESHOLD, &Edit::Number(-30)), Ok(()));
        assert_eq!(
            page.vm().snapshot().prefs.stages.sensitivity,
            Sensitivity::Threshold(Decibels(-30))
        );
    }

    #[test]
    fn a_refused_value_names_the_page_and_why() {
        let page = page();
        let refused = page.edit(THRESHOLD, &Edit::Number(9));
        assert_eq!(
            refused,
            Err(SettingsEditError::Refused {
                page: "voice".to_owned(),
                reason: "a sensitivity of 9 dB is outside -100 to 0 dB".to_owned()
            })
        );
        assert_eq!(
            page.edit("nope", &Edit::Toggle(true)),
            Err(SettingsEditError::UnknownRow {
                page: "voice".to_owned(),
                row: "nope".to_owned()
            })
        );
    }

    #[test]
    fn the_test_button_starts_and_stops_the_mic_test() {
        let page = page();
        assert_eq!(page.edit(TEST, &Edit::Action(TEST)), Ok(()));
        assert!(page.vm().snapshot().testing);
        assert_eq!(page.edit(TEST, &Edit::Action(TEST)), Ok(()));
        assert!(!page.vm().snapshot().testing);
    }

    #[test]
    fn the_delay_follows_the_noise_suppressor() {
        let stages = |noise| VoiceStages {
            noise,
            ..VoiceStages::default()
        };
        assert_eq!(added_delay(&stages(NoiseSuppression::Off)), Millis(0));
        assert_eq!(added_delay(&stages(NoiseSuppression::Standard)), Millis(10));
        assert_eq!(
            added_delay(&stages(NoiseSuppression::Strong {
                max_reduction: None
            })),
            Millis(40)
        );
    }

    fn easy_effects() -> UpstreamFinding {
        UpstreamFinding {
            processor: photon_api::voice::Upstream::EasyEffects,
            latency: None,
            device: Arc::from("default"),
        }
    }

    #[test]
    fn processing_found_upstream_turns_photons_copies_off_and_says_so() {
        let page = Arc::new(page());
        page.follow_upstream();
        assert!(!row_ids(&page).contains(&UPSTREAM));

        page.control().set_upstream(Some(easy_effects()));
        let vm = page.vm().snapshot();
        assert_eq!(vm.in_effect.noise, NoiseSuppression::Off);
        assert!(!vm.in_effect.auto_gain && !vm.in_effect.high_pass);
        assert!(vm.in_effect.echo_cancel);
        assert_eq!(
            vm.prefs,
            VoicePrefs::default(),
            "the choices themselves stay"
        );
        assert_eq!(vm.added_delay, Millis(0));
        assert_eq!(
            page.control().voice().stages,
            vm.in_effect,
            "the microphone follows"
        );
        assert!(row_ids(&page).contains(&UPSTREAM));

        page.control().set_upstream(None);
        assert_eq!(page.vm().snapshot().in_effect, VoicePrefs::default().stages);
        assert!(!row_ids(&page).contains(&UPSTREAM));
    }

    #[test]
    fn use_photons_anyway_keeps_every_stage_on_that_microphone() {
        let page = Arc::new(page());
        page.follow_upstream();
        page.control().set_upstream(Some(easy_effects()));
        assert_eq!(page.edit(UPSTREAM, &Edit::Toggle(true)), Ok(()));
        let vm = page.vm().snapshot();
        assert_eq!(vm.prefs.ignore_upstream_on, [Arc::from("default")]);
        assert!(
            vm.upstream
                .as_ref()
                .is_some_and(|upstream| upstream.ignored)
        );
        assert_eq!(vm.in_effect, vm.prefs.stages);
    }

    #[test]
    fn use_photons_anyway_needs_something_upstream() {
        assert_eq!(
            page().edit(UPSTREAM, &Edit::Toggle(true)),
            Err(SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: UPSTREAM.to_owned(),
            })
        );
    }
}
