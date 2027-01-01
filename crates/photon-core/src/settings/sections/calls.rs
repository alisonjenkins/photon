//! The calls page: how a tile shows who is speaking, whether camera video is decoded on the
//! GPU, and the way to the device picker while a call is held.
//!
//! The core keeps the choices and publishes them as [`CallPrefs`] for the GUI, which draws
//! the look and applies the GPU switch itself. The call service tells the page when a call
//! is held, so the device button shows only then.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_api::calls::{CallDevice, CallPrefs, CallStatus, CallVm, DeviceKind, SpeakingLook};
use photon_api::events::Surface;
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_platform::awake::StayAwake;
use photon_platform::overlay::Overlay;
use photon_platform::loudness::EvenLoudness;
use photon_platform::voice_places::VoicePlaces;
use serde::{Deserialize, Serialize};

use crate::call::cut_off::KeptCall;
use crate::call_log::KeptPastCalls;
use crate::call::heard_first::HeardFirst;
use crate::call::remote::FULL_VOLUME_PERCENT;
use crate::call::video_quality::{VideoQuality, VideoQualityControl};
use crate::device_check::CallStart;
use crate::call_overlay::CallOverlay;
use crate::keep_awake::KeepAwake;
use crate::request_ui_wake;
use crate::settings::sections::call_overlay;
use crate::settings::sections::call_overlay::{KeptOverlay, OVERLAY, OVERLAY_CORNER};
use crate::settings::transfer::Moved;
use crate::settings::{Applied, Setting, SettingsError, SettingsService};
use crate::settings::sections::heard_first::KeptHeardFirst;
use crate::settings::sections::lower_others::{KeptLowerOthers, LOWER_OTHERS, LowerOthers};
use crate::settings::sections::ring_ask::{KeptRingAsk, RING_ASK};
use crate::settings::sections::ring_speaker::KeptRingSpeaker;
use crate::settings::sections::share_clip;
use crate::settings::sections::share_clip::CLIP_LENGTH;
use crate::settings::sections::video_format;
use crate::share_clip::Clips;
use crate::speakers::SpeakerChoice;
use crate::voice::OverhearChoice;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "calls",
    title: "Calls",
    group: PageGroup::Calls,
    order: 30,
};

const END_DIRECT: &str = "end-direct";
/// The row and button that open the device picker.
pub const DEVICES: &str = "devices";
/// The row that picks the speaker; [`crate::speakers::Speakers`] applies it.
pub const SPEAKER: &str = "speaker";
/// The row that turns the check of the devices before a call on and off.
pub const DEVICE_CHECK: &str = "device_check";
const VOICE_PLACES: &str = "voice-places";
const EVEN_LOUDNESS: &str = "even-loudness";
const KEEP_AWAKE: &str = "keep-awake";
const TALKING_MUTED: &str = "talking-muted";
/// The row for whether calls start with the microphone on.
pub const MICROPHONE_ON: &str = "microphone_on";
/// The row for whether video calls start with the camera on.
pub const CAMERA_ON: &str = "camera_on";
const SPEAKING: &str = "speaking";
const GPU_JPEG: &str = "gpu_jpeg";
const OWN_CAMERA: &str = "show-own-camera";
const WITHOUT_VIDEO: &str = "show-without-video";
const CAMERA_QUALITY: &str = "camera-quality";
const SHARE_QUALITY: &str = "share-quality";
const LOW_BANDWIDTH: &str = "low-bandwidth";
const ADAPT_CAMERAS: &str = "adapt-cameras";

/// Whether Photon encodes the video it sends. In a browser, the browser does.
const SENDS_VIDEO_ITSELF: bool = cfg!(not(target_arch = "wasm32"));

/// [`SpeakingLook`] as its file names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SavedLook {
    #[default]
    Glow,
    Edge,
    Off,
}

impl From<SavedLook> for SpeakingLook {
    fn from(saved: SavedLook) -> Self {
        match saved {
            SavedLook::Glow => Self::Glow,
            SavedLook::Edge => Self::Edge,
            SavedLook::Off => Self::Off,
        }
    }
}

impl From<SpeakingLook> for SavedLook {
    fn from(look: SpeakingLook) -> Self {
        match look {
            SpeakingLook::Glow => Self::Glow,
            SpeakingLook::Edge => Self::Edge,
            SpeakingLook::Off => Self::Off,
        }
    }
}

/// The speaking look, in the file the Bevy page wrote before the page moved here.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct CallLook {
    speaking: SavedLook,
}

impl Setting for CallLook {
    const KEY: &'static str = "call_look";
}

/// The GPU switch, in the file the Bevy page wrote before the page moved here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct VideoPrefs {
    gpu_jpeg_decode: bool,
}

impl Default for VideoPrefs {
    fn default() -> Self {
        Self {
            gpu_jpeg_decode: true,
        }
    }
}

impl Setting for VideoPrefs {
    const KEY: &'static str = "video_prefs";
}

/// Which tiles a call shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptTiles {
    own_camera: bool,
    without_video: bool,
}

impl Default for KeptTiles {
    fn default() -> Self {
        Self {
            own_camera: true,
            without_video: true,
        }
    }
}

impl Setting for KeptTiles {
    const KEY: &'static str = "call_tiles";
}

/// The picked speaker; empty for the system default. Its name is kept so that it can be
/// shown while the speaker is unplugged.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptSpeaker {
    id: String,
    label: String,
}

impl Setting for KeptSpeaker {
    const KEY: &'static str = "speaker";
}

/// The microphone and camera picked last, by id; empty for the system default.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptDevices {
    microphone: String,
    camera: String,
}

impl Setting for KeptDevices {
    const KEY: &'static str = "call_devices";
}

/// Whether calls start with the microphone and the camera on. A voice call starts without the
/// camera whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptOn {
    microphone: bool,
    camera: bool,
}

impl Default for KeptOn {
    fn default() -> Self {
        Self {
            microphone: true,
            camera: true,
        }
    }
}

impl Setting for KeptOn {
    const KEY: &'static str = "call_starts_on";
}

/// Whether a direct call ends when the other person leaves it. Off until turned on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptEnd {
    when_left_alone: bool,
}

impl Setting for KeptEnd {
    const KEY: &'static str = "end_direct_calls";
}

/// How loud each person plays: user id -> percent, for those not at full volume.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptVolumes {
    people: BTreeMap<String, u16>,
}

impl Setting for KeptVolumes {
    const KEY: &'static str = "call_volumes";
}

/// Whether the devices are checked before a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptCheck {
    before_joining: bool,
}

impl Default for KeptCheck {
    fn default() -> Self {
        Self {
            before_joining: true,
        }
    }
}

impl Setting for KeptCheck {
    const KEY: &'static str = "device_check";
}

/// The switch for ending a direct call that the other person left.
fn end_direct_row(on: bool) -> Row {
    Row::toggle(END_DIRECT, "End a direct call when the other person leaves", on)
        .hint("Waits 15 seconds, in case they come back. Calls in rooms go on.")
}

/// Whether the screen is kept on through a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptAwake {
    in_calls: bool,
}

impl Default for KeptAwake {
    fn default() -> Self {
        Self { in_calls: true }
    }
}

impl Setting for KeptAwake {
    const KEY: &'static str = "keep_awake";
}

/// The switch for hearing people from where they are on screen.
fn voice_places_row(on: bool) -> Row {
    Row::toggle(VOICE_PLACES, "Hear people from where they are on screen", on).hint(
        "Voices on the left of the call come more from the left, and those on the right from \
         the right. Best with headphones or two speakers.",
    )
}

/// Whether voices come from where people are on screen.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptVoicePlaces {
    as_on_screen: bool,
}

impl Setting for KeptVoicePlaces {
    const KEY: &'static str = "voice_places";
}

/// Whether the user is told when they talk while muted. Off until asked for, as it keeps the
/// microphone open.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptTalkingMuted {
    warn: bool,
}

impl Setting for KeptTalkingMuted {
    const KEY: &'static str = "talking_muted";
}

/// The switch for the warning about talking while muted.
fn talking_muted_row(on: bool) -> Row {
    Row::toggle(TALKING_MUTED, "Warn me when I talk while muted", on).hint(
        "Photon then listens to your microphone while you are muted in a call, so your desktop \
         shows it in use. Nothing is sent or kept.",
    )
}

/// What of this page travels to another computer: not its devices, how loud each person is,
/// nor what suits one connection.
pub(crate) const fn moved() -> [Moved; 13] {
    [
        Moved::whole::<CallLook>(),
        Moved::whole::<KeptLowerOthers>(),
        Moved::whole::<KeptTiles>(),
        Moved::whole::<KeptOn>(),
        Moved::whole::<KeptEnd>(),
        Moved::whole::<KeptCheck>(),
        Moved::whole::<KeptRingAsk>(),
        Moved::whole::<KeptLoudness>(),
        Moved::whole::<KeptAwake>(),
        Moved::whole::<KeptVoicePlaces>(),
        Moved::whole::<share_clip::KeptClipLength>(),
        Moved::whole::<KeptTalkingMuted>(),
        Moved::whole::<KeptOverlay>(),
    ]
}

/// The switch for bringing everyone to one loudness.
fn even_loudness_row(on: bool) -> Row {
    Row::toggle(EVEN_LOUDNESS, "Even out how loud people are", on).hint(
        "Turns quiet voices up and loud ones down, bit by bit. The volume you set for someone \
         counts on top of it, and shared screens are left alone.",
    )
}

/// Whether everyone in a call is brought to one loudness.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptLoudness {
    even: bool,
}

impl Setting for KeptLoudness {
    const KEY: &'static str = "call_loudness";
}

/// The switch for keeping the screen on.
fn keep_awake_row(on: bool) -> Row {
    Row::toggle(KEEP_AWAKE, "Keep the screen on in a call", on)
        .hint("The screen does not dim, turn off or lock by itself until you leave.")
}

/// The switches for what is on when a call starts.
fn start_rows(on: KeptOn) -> [Row; 2] {
    [
        Row::toggle(MICROPHONE_ON, "Join with the microphone on", on.microphone)
            .hint("Follows what you last chose in the check before a call."),
        Row::toggle(CAMERA_ON, "Join video calls with the camera on", on.camera)
            .hint("Voice calls always start with the camera off."),
    ]
}

/// The switch for the check before a call.
fn device_check_row(on: bool) -> Row {
    Row::toggle(DEVICE_CHECK, "Check devices before joining", on)
        .hint("Shows your camera and microphone before you join a call.")
}

/// How much data the user's own camera and screen share are sent with.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptQuality {
    camera: VideoQuality,
    share: VideoQuality,
}

impl Setting for KeptQuality {
    const KEY: &'static str = "call_quality";
}

/// Whether calls use as little data as they can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct KeptLowBandwidth {
    on: bool,
    /// Other people's cameras get smaller while the connection cannot take them.
    adapts: bool,
}

impl Default for KeptLowBandwidth {
    fn default() -> Self {
        Self {
            on: false,
            adapts: true,
        }
    }
}

impl Setting for KeptLowBandwidth {
    const KEY: &'static str = "call_low_bandwidth";
}

fn low_bandwidth_rows(kept: KeptLowBandwidth) -> [Row; 2] {
    [
        Row::toggle(LOW_BANDWIDTH, "Low bandwidth", kept.on).hint(
            "For a slow or metered connection. Other people's cameras stop, yours is sent very \
             small and your screen share at 720p. Sound and the shares you watch go on.",
        ),
        Row::toggle(
            ADAPT_CAMERAS,
            "Put sound first on a weak connection",
            kept.adapts,
        )
        .hint(
            "When too much of a call gets lost on its way to you, other people's cameras get \
             smaller, and stop if that is not enough. They come back once it is better.",
        ),
    ]
}

/// The choices of how the camera and a shared screen are sent.
fn quality_rows(kept: KeptQuality) -> [Row; 2] {
    let at = |listed: &[VideoQuality], kept| {
        let mut listed = listed.iter();
        listed.position(|quality| *quality == kept).unwrap_or_default()
    };
    [
        Row::choice(
            CAMERA_QUALITY,
            "Your camera's quality",
            [
                "Save data (360p)",
                "Standard (720p)",
                "Sharper (720p, twice the data)",
            ],
            at(&VideoQuality::CAMERA, kept.camera),
        )
        .hint("Sharper needs a good upload. A call you are in follows at once."),
        Row::choice(
            SHARE_QUALITY,
            "Your screen share's quality",
            [
                "Save data (720p)",
                "Standard (1080p)",
                "Sharper (1080p, twice the data)",
                "Text (up to 1440p, 10 pictures a second)",
                "Smooth (720p, 60 pictures a second)",
            ],
            at(&VideoQuality::SCREEN, kept.share),
        )
        .hint("Sharper helps with games and video. Text keeps small letters readable, as in \
             code, and Smooth is for fast games; both work fully from the next share on. A \
             stream from OBS is sent as OBS made it."),
    ]
}

/// The speaker row, or nothing where there is no choice to offer.
fn speaker_row(speakers: &SpeakerChoice) -> Option<Row> {
    if speakers.listed.is_empty() {
        return None;
    }
    let options = std::iter::once("System default")
        .chain(speakers.listed.iter().map(|speaker| &*speaker.label));
    Some(
        Row::choice(SPEAKER, "Speaker", options, speakers.selected())
            .hint("Calls and sounds play through it."),
    )
}

/// The switch for GPU JPEG decoding. Offered only where there is a GPU path to switch.
fn gpu_jpeg_row(on: bool) -> Row {
    Row::toggle(GPU_JPEG, "Decode camera video on the GPU", on).hint(
        "Most webcams send JPEG. The GPU can decode, scale and encode it with almost no CPU. \
         Turn this off if your graphics driver misbehaves with the camera on; the CPU does \
         the work instead. The PHOTON_GPU_JPEG=0 environment variable also turns it off.",
    )
}

/// The rows for `prefs` and `speakers`, offering the device picker while a call is `held`.
#[must_use]
pub fn rows(prefs: CallPrefs, held: bool, speakers: &SpeakerChoice) -> Vec<Row> {
    let selected = SpeakingLook::ALL
        .iter()
        .position(|candidate| *candidate == prefs.speaking)
        .unwrap_or_default();
    let devices = Row::note(DEVICES, "Microphone and camera");
    let devices = if held {
        devices
            .hint("Switch what this call uses. Ctrl+Shift+G.")
            .action(DEVICES, "Choose…")
    } else {
        devices.hint("Join a call to switch devices. Ctrl+Shift+G in a call.")
    };
    let mut rows = vec![
        Row::choice(
            SPEAKING,
            "Speaking indicator",
            SpeakingLook::ALL.map(SpeakingLook::label),
            selected,
        )
        .hint("How a call tile shows that its person is talking."),
        Row::toggle(OWN_CAMERA, "Show my own camera", prefs.show_own_camera)
            .hint("Others see you either way."),
        Row::toggle(
            WITHOUT_VIDEO,
            "Show people without video",
            prefs.show_without_video,
        )
        .hint(
            "When off, they are hidden while someone else has a camera or a screen on. You \
             still hear them.",
        ),
        devices,
    ];
    rows.extend(speaker_row(speakers));
    if cfg!(target_os = "linux") {
        rows.push(gpu_jpeg_row(prefs.gpu_jpeg_decode));
    }
    rows
}

/// Whether `call` is held: joining, in, or trying to get back into a call.
#[must_use]
pub const fn holds_call(call: &CallVm) -> bool {
    !matches!(call.status, CallStatus::Idle | CallStatus::Leaving) && call.room.is_some()
}

/// Keeps the calls page and the [`CallPrefs`] in step with the kept choices and the call.
#[derive(Debug)]
pub struct CallsPage {
    settings: Mutex<Arc<SettingsService>>,
    /// Whether a call is held. Its lock is held while the page is shown, so two changes
    /// racing cannot leave the older one on screen.
    held: Mutex<bool>,
    prefs: Observable<CallPrefs>,
    /// What the speaker row shows.
    speakers: Mutex<SpeakerChoice>,
    /// What the row for ringing shows.
    pub(super) ring_speakers: Mutex<SpeakerChoice>,
    /// Whether the check before a call is there to switch.
    offers_check: AtomicBool,
    /// Turns other apps down while people speak.
    pub(super) lower_others: LowerOthers,
    /// Keeps the screen on through a call.
    awake: KeepAwake,
    /// Tell the user when they talk while muted.
    talking_muted: OverhearChoice,
    /// Lists the people in the call over other windows.
    overlay: CallOverlay,
    /// The switch the call audio follows. Set once by the frontend, or there is none.
    even_loudness: Mutex<Option<EvenLoudness>>,
    /// The places the call audio follows. Set once by the frontend, or there are none.
    voice_places: Mutex<Option<VoicePlaces>>,
    /// What every call's camera and share follow.
    clips: Arc<Clips>,
    quality: Arc<VideoQualityControl>,
    /// Whom every call plays over the others.
    pub(super) heard_first: Arc<HeardFirst>,
}

impl CallsPage {
    /// The page, shown at once in `settings` with the choices kept there and no call held.
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        keep(&settings);
        let page = Self {
            prefs: Observable::new(prefs_in(&settings), request_ui_wake),
            settings: Mutex::new(settings),
            held: Mutex::new(false),
            speakers: Mutex::default(),
            ring_speakers: Mutex::default(),
            offers_check: AtomicBool::new(false),
            lower_others: LowerOthers::default(),
            awake: KeepAwake::default(),
            talking_muted: OverhearChoice::default(),
            overlay: CallOverlay::default(),
            even_loudness: Mutex::default(),
            voice_places: Mutex::default(),
            clips: Arc::default(),
            quality: Arc::default(),
            heard_first: Arc::default(),
        };
        page.show(false);
        page
    }

    /// Keeps as much of the own share as the page says.
    pub(crate) const fn clips(&self) -> &Arc<Clips> {
        &self.clips
    }

    /// Offer clips of the own share, which go to `folder`.
    pub(crate) fn offer_clips(&self, folder: std::path::PathBuf) {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        self.clips.use_folder(folder);
        self.show(*held);
        drop(held);
    }

    /// How the camera and a shared screen are sent, as the page says.
    pub(crate) const fn quality(&self) -> &Arc<VideoQualityControl> {
        &self.quality
    }

    /// Keep the choices in `settings`, and show the page there, from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        keep(&settings);
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        self.show(*held);
        drop(held);
    }

    /// The choices a GUI applies itself.
    #[must_use]
    pub const fn prefs(&self) -> &Observable<CallPrefs> {
        &self.prefs
    }

    /// What the speaker row shows.
    pub(crate) fn speakers(&self) -> SpeakerChoice {
        let speakers = self.speakers.lock().unwrap_or_else(PoisonError::into_inner);
        speakers.clone()
    }

    /// Show these speakers in the speaker row, and `ringing` in the one for incoming calls.
    pub(crate) fn show_speakers(&self, speakers: SpeakerChoice, ringing: SpeakerChoice) {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        *self.speakers.lock().unwrap_or_else(PoisonError::into_inner) = speakers;
        *self.ring_speakers.lock().unwrap_or_else(PoisonError::into_inner) = ringing;
        self.show(*held);
        drop(held);
    }

    /// The speaker picked in this run or an earlier one; `None` is the system default.
    pub(crate) fn kept_speaker(&self) -> Option<CallDevice> {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let kept = settings.value::<KeptSpeaker>()?;
        (!kept.id.is_empty()).then(|| CallDevice {
            id: kept.id.into(),
            label: kept.label.into(),
        })
    }

    /// Keep `speaker` as the one picked.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn keep_speaker(&self, speaker: Option<&CallDevice>) -> Result<(), SettingsError> {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let kept = speaker.map_or_else(KeptSpeaker::default, |speaker| KeptSpeaker {
            id: speaker.id.to_string(),
            label: speaker.label.to_string(),
        });
        settings.set(&kept).map(|_| ())
    }

    pub(crate) fn kept_in(&self) -> Arc<SettingsService> {
        Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What a call starts with: the microphone and camera picked last, on or off as chosen last,
    /// and how loud each person was set.
    pub(crate) fn kept_devices(&self) -> CallStart {
        let kept = self.kept_in().value::<KeptDevices>().unwrap_or_default();
        let on = self.kept_on();
        let volumes = self.kept_in().value::<KeptVolumes>().unwrap_or_default();
        let picked = |id: String| (!id.is_empty()).then_some(id);
        CallStart {
            microphone: picked(kept.microphone),
            microphone_on: on.microphone,
            camera_on: on.camera,
            camera: picked(kept.camera),
            volumes: volumes.people.into_iter().collect(),
            ..CallStart::default()
        }
    }

    /// Keep `device` as the microphone or camera calls start with.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn keep_device(
        &self,
        kind: DeviceKind,
        device: Option<&str>,
    ) -> Result<(), SettingsError> {
        let settings = self.kept_in();
        let mut kept = settings.value::<KeptDevices>().unwrap_or_default();
        let id = device.unwrap_or_default().to_owned();
        match kind {
            DeviceKind::Microphone => kept.microphone = id,
            DeviceKind::Camera => kept.camera = id,
            DeviceKind::Speaker => return Ok(()),
        }
        settings.set(&kept).map(|_| ())
    }

    /// Keep `percent` as how loud `user_id` plays in every call.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn keep_volume(&self, user_id: &str, percent: u16) -> Result<(), SettingsError> {
        let settings = self.kept_in();
        let mut kept = settings.value::<KeptVolumes>().unwrap_or_default();
        if percent == FULL_VOLUME_PERCENT {
            kept.people.remove(user_id);
        } else {
            kept.people.insert(user_id.to_owned(), percent);
        }
        settings.set(&kept).map(|_| ())
    }

    fn kept_on(&self) -> KeptOn {
        self.kept_in().value::<KeptOn>().unwrap_or_default()
    }

    /// Start calls with the microphone or camera `on` or not from here on.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn keep_on(&self, kind: DeviceKind, on: bool) -> Result<(), SettingsError> {
        let mut kept = self.kept_on();
        match kind {
            DeviceKind::Microphone => kept.microphone = on,
            DeviceKind::Camera => kept.camera = on,
            DeviceKind::Speaker => return Ok(()),
        }
        let saved = self.kept_in().set(&kept);
        self.show_again();
        saved.map(|_| ())
    }

    /// Whether the devices are checked before a call.
    pub(crate) fn checks_devices(&self) -> bool {
        let kept = self.kept_in().value::<KeptCheck>().unwrap_or_default();
        kept.before_joining
    }

    /// Whether a direct call ends when the other person leaves it.
    pub(crate) fn ends_direct_calls(&self) -> bool {
        let kept = self.kept_in().value::<KeptEnd>().unwrap_or_default();
        kept.when_left_alone
    }

    /// There is a device check: show its switch.
    pub(crate) fn offer_device_check(&self) {
        self.offers_check.store(true, Ordering::Relaxed);
        self.show_again();
    }

    /// Join without a check from now on, or with one again.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn skip_device_check(&self, skip: bool) -> Result<(), SettingsError> {
        let kept = self.kept_in().set(&KeptCheck {
            before_joining: !skip,
        });
        self.show_again();
        kept.map(|_| ())
    }

    /// Whether the user asked to be told when they talk while muted.
    pub(crate) fn overhears_muted(&self) -> bool {
        self.talking_muted.is_on()
    }

    /// Turn `audio` as the page says, and show the switch for it.
    pub(crate) fn use_even_loudness(&self, audio: EvenLoudness) {
        *self.even_loudness.lock().unwrap_or_else(PoisonError::into_inner) = Some(audio);
        self.show_again();
    }

    fn call_loudness(&self) -> Option<EvenLoudness> {
        let audio = self.even_loudness.lock().unwrap_or_else(PoisonError::into_inner);
        audio.clone()
    }

    pub(crate) fn use_voice_places(&self, audio: VoicePlaces) {
        *self.voice_places.lock().unwrap_or_else(PoisonError::into_inner) = Some(audio);
        self.show_again();
    }

    fn call_voice_places(&self) -> Option<VoicePlaces> {
        let audio = self.voice_places.lock().unwrap_or_else(PoisonError::into_inner);
        audio.clone()
    }

    /// Where each person is on screen now, from -1 on the left to 1 on the right.
    pub(crate) fn place_voices(&self, places: &[(photon_api::UserId, f32)]) {
        if let Some(audio) = self.call_voice_places() {
            audio.place(places.iter().map(|(user, place)| (user.as_str().to_owned(), *place)));
        }
    }

    /// Keep the screen on through calls with `desktop`, and show the switch for it.
    pub(crate) fn use_stay_awake(&self, desktop: Arc<dyn StayAwake>) {
        self.awake.use_desktop(desktop);
        self.show_again();
    }

    /// List the people in the call over other windows with `desktop`, and offer to.
    pub(crate) fn use_overlay(&self, desktop: Arc<dyn Overlay>) {
        self.overlay.use_desktop(desktop);
        self.show_again();
    }

    /// Photon's window got the keyboard, or lost it.
    pub(crate) fn window_focused(&self, focused: bool) {
        self.overlay.window_focused(focused);
    }

    /// Photon was locked, or unlocked.
    pub(crate) fn locked(&self, locked: bool) {
        self.overlay.locked(locked);
    }

    pub(super) fn show_again(&self) {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        self.show(*held);
        drop(held);
    }

    /// The call changed; the device button follows whether one is held.
    pub fn call(&self, call: &CallVm) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let now = holds_call(call);
        // A call that failed waits to be left, perhaps all night.
        let failed = matches!(call.status, CallStatus::Failed(_));
        self.awake.set_in_call(now && !failed);
        self.overlay.follow(call, now && !failed);
        if *held != now {
            *held = now;
            self.show(*held);
        }
        drop(held);
    }

    /// Applies `edit` to `row`. A press of the device button returns the picker for the
    /// frontend to open.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] for a row or edit the page does not take, the device
    /// button among them while no call is held; [`SettingsEditError::Save`] when the choice
    /// could not be kept, though it still applies until the next start.
    pub fn edit(&self, row: &str, edit: &Edit) -> Result<Option<Surface>, SettingsEditError> {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let saved = match (row, edit) {
            (SPEAKING, Edit::Choose(index)) => match SpeakingLook::ALL.get(*index) {
                Some(look) => settings.set(&CallLook {
                    speaking: SavedLook::from(*look),
                }),
                None => return Err(unknown_row(row)),
            },
            (OWN_CAMERA, Edit::Toggle(on)) => settings.set(&KeptTiles {
                own_camera: *on,
                ..settings.value::<KeptTiles>().unwrap_or_default()
            }),
            (WITHOUT_VIDEO, Edit::Toggle(on)) => settings.set(&KeptTiles {
                without_video: *on,
                ..settings.value::<KeptTiles>().unwrap_or_default()
            }),
            (GPU_JPEG, Edit::Toggle(on)) if cfg!(target_os = "linux") => {
                settings.set(&VideoPrefs {
                    gpu_jpeg_decode: *on,
                })
            }
            (LOW_BANDWIDTH, Edit::Toggle(on)) if SENDS_VIDEO_ITSELF => {
                settings.set(&KeptLowBandwidth {
                    on: *on,
                    ..settings.value().unwrap_or_default()
                })
            }
            (ADAPT_CAMERAS, Edit::Toggle(on)) if SENDS_VIDEO_ITSELF => {
                settings.set(&KeptLowBandwidth {
                    adapts: *on,
                    ..settings.value().unwrap_or_default()
                })
            }
            (CAMERA_QUALITY | SHARE_QUALITY, Edit::Choose(index)) if SENDS_VIDEO_ITSELF => {
                let mut kept = settings.value::<KeptQuality>().unwrap_or_default();
                let (listed, picked) = if row == CAMERA_QUALITY {
                    (VideoQuality::CAMERA.as_slice(), &mut kept.camera)
                } else {
                    (VideoQuality::SCREEN.as_slice(), &mut kept.share)
                };
                *picked = *listed.get(*index).ok_or_else(|| unknown_row(row))?;
                settings.set(&kept)
            }
            (video_format::VIDEO_FORMAT, Edit::Choose(index)) if SENDS_VIDEO_ITSELF => {
                video_format::pick(&settings, *index)?
            }
            (DEVICE_CHECK, Edit::Toggle(on)) if self.offers_check.load(Ordering::Relaxed) => {
                settings.set(&KeptCheck {
                    before_joining: *on,
                })
            }
            (VOICE_PLACES, Edit::Toggle(on)) if self.call_voice_places().is_some() => {
                settings.set(&KeptVoicePlaces { as_on_screen: *on })
            }
            (EVEN_LOUDNESS, Edit::Toggle(on)) if self.call_loudness().is_some() => {
                settings.set(&KeptLoudness { even: *on })
            }
            (KEEP_AWAKE, Edit::Toggle(on)) if self.awake.is_offered() => {
                settings.set(&KeptAwake { in_calls: *on })
            }
            (CLIP_LENGTH, Edit::Choose(index)) => share_clip::pick(&settings, *index)?,
            (LOWER_OTHERS, Edit::Choose(index)) if self.lower_others.is_offered() => {
                settings.set(&KeptLowerOthers::at(*index).ok_or_else(|| unknown_row(row))?)
            }
            (OVERLAY | OVERLAY_CORNER, _) if self.overlay.is_offered() => {
                call_overlay::pick(&settings, row, edit)?
            }
            (RING_ASK, Edit::Toggle(on)) => settings.set(&KeptRingAsk { ask: *on }),
            (TALKING_MUTED, Edit::Toggle(on)) => settings.set(&KeptTalkingMuted { warn: *on }),
            (MICROPHONE_ON, Edit::Toggle(on)) => settings.set(&KeptOn {
                microphone: *on,
                ..self.kept_on()
            }),
            (CAMERA_ON, Edit::Toggle(on)) => settings.set(&KeptOn {
                camera: *on,
                ..self.kept_on()
            }),
            (END_DIRECT, Edit::Toggle(on)) => settings.set(&KeptEnd {
                when_left_alone: *on,
            }),
            (DEVICES, Edit::Action(DEVICES)) if *held => {
                tracing::debug!("calls page asked for the device picker");
                return Ok(Some(Surface::DevicePicker));
            }
            _ => return Err(unknown_row(row)),
        };
        if !matches!(saved, Ok(Applied::Unchanged)) {
            self.show(*held);
        }
        drop(held);
        saved.map(|_| None).map_err(|error| saved_error(&error))
    }

    /// Shows the page and publishes the prefs, each only when it changed. The caller holds
    /// the lock on [`Self::held`] and passes its value.
    fn show(&self, held: bool) {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let first = settings.value::<KeptHeardFirst>().unwrap_or_default();
        self.heard_first.set(first.people);
        let prefs = prefs_in(&settings);
        let mut rows = rows(prefs, held, &self.speakers());
        self.add_ring_row(&mut rows);
        if SENDS_VIDEO_ITSELF {
            let kept = settings.value::<KeptQuality>().unwrap_or_default();
            self.quality.set(kept.camera, kept.share);
            let low = settings.value::<KeptLowBandwidth>().unwrap_or_default();
            self.quality.set_low_bandwidth(low.on);
            self.quality.set_adapts_cameras(low.adapts);
            rows.extend(low_bandwidth_rows(low));
            let (row, codec) = video_format::shown(&settings);
            self.quality.set_codec(codec);
            rows.push(row);
            rows.extend(quality_rows(kept));
        }
        share_clip::show(&self.clips, &settings, &mut rows);
        rows.extend(start_rows(
            settings.value::<KeptOn>().unwrap_or_default(),
        ));
        if self.offers_check.load(Ordering::Relaxed) {
            rows.push(device_check_row(self.checks_devices()));
        }
        rows.push(self.ring_ask_row());
        let warn = settings.value::<KeptTalkingMuted>().unwrap_or_default().warn;
        self.talking_muted.set(warn);
        rows.push(talking_muted_row(warn));
        rows.extend(self.lower_others_row(&settings));
        rows.push(end_direct_row(self.ends_direct_calls()));
        call_overlay::show(&self.overlay, &settings, &mut rows);
        let awake = settings.value::<KeptAwake>().unwrap_or_default().in_calls;
        self.awake.set_wanted(awake);
        if self.awake.is_offered() {
            rows.push(keep_awake_row(awake));
        }
        if let Some(audio) = self.call_voice_places() {
            let on = settings.value::<KeptVoicePlaces>().unwrap_or_default().as_on_screen;
            audio.turn(on);
            rows.push(voice_places_row(on));
        }
        if let Some(audio) = self.call_loudness() {
            let even = settings.value::<KeptLoudness>().unwrap_or_default().even;
            audio.set(even);
            rows.push(even_loudness_row(even));
        }
        settings.show(Page { info: PAGE, rows });
        if *self.prefs.snapshot() != prefs {
            self.prefs.publish(prefs);
        }
    }
}

/// Keep the page's choices in `settings`, read from where it keeps its files.
fn keep(settings: &SettingsService) {
    settings.keep::<CallLook>();
    settings.keep::<super::hidden_reactions::HiddenReactions>();
    settings.keep::<video_format::KeptVideoFormat>();
    settings.keep::<KeptVoicePlaces>();
    settings.keep::<KeptAwake>();
    settings.keep::<KeptCall>();
    settings.keep::<KeptCheck>();
    settings.keep::<share_clip::KeptClipLength>();
    settings.keep::<KeptDevices>();
    settings.keep::<KeptLoudness>();
    settings.keep::<KeptLowerOthers>();
    settings.keep::<KeptOn>();
    settings.keep::<KeptHeardFirst>();
    settings.keep::<KeptRingSpeaker>();
    settings.keep::<KeptPastCalls>();
    settings.keep::<KeptRingAsk>();
    settings.keep::<KeptVolumes>();
    settings.keep::<KeptOverlay>();
    settings.keep::<KeptEnd>();
    settings.keep::<KeptSpeaker>();
    settings.keep::<KeptTalkingMuted>();
    settings.keep::<KeptTiles>();
    settings.keep::<VideoPrefs>();
    settings.keep::<KeptLowBandwidth>();
    settings.keep::<KeptQuality>();
}

/// The choices kept in `settings`.
fn prefs_in(settings: &SettingsService) -> CallPrefs {
    let look = settings.value::<CallLook>().unwrap_or_default();
    let tiles = settings.value::<KeptTiles>().unwrap_or_default();
    let video = settings.value::<VideoPrefs>().unwrap_or_default();
    CallPrefs {
        speaking: look.speaking.into(),
        gpu_jpeg_decode: video.gpu_jpeg_decode,
        show_own_camera: tiles.own_camera,
        show_without_video: tiles.without_video,
    }
}

pub(crate) fn unknown_row(row: &str) -> SettingsEditError {
    SettingsEditError::UnknownRow {
        page: PAGE.id.to_owned(),
        row: row.to_owned(),
    }
}

pub(crate) fn saved_error(error: &SettingsError) -> SettingsEditError {
    SettingsEditError::Save {
        page: PAGE.id.to_owned(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::parse;

    #[test]
    fn the_files_read_as_the_bevy_page_wrote_them() {
        let edge = parse::<CallLook>(br#"{"speaking": "edge"}"#);
        assert_eq!(edge.ok().map(|look| look.speaking), Some(SavedLook::Edge));
        let off = parse::<VideoPrefs>(br#"{"gpu_jpeg_decode": false}"#);
        assert_eq!(off.ok().map(|video| video.gpu_jpeg_decode), Some(false));
        assert_eq!(CallLook::KEY, "call_look");
        assert_eq!(VideoPrefs::KEY, "video_prefs");
    }

    #[test]
    fn every_look_round_trips_through_its_saved_name() {
        for look in SpeakingLook::ALL {
            assert_eq!(SpeakingLook::from(SavedLook::from(look)), look);
        }
    }
}
