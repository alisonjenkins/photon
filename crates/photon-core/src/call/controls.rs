//! In-call controls: mute, camera on and off, and device change (T110, FR-015).
//!
//! [`CallControls`] owns the microphone and camera captures and keeps them in step with what
//! the [`CallSession`] publishes. Muting or turning the camera off stops the capture (so the
//! device is released) and unpublishes the track; the call itself stays up. Changing a device
//! starts the new capture first, so a device that fails to open leaves the old one running,
//! then republishes the track.
//!
//! A screen share is not the controls' business: it sits behind the [`ShareControl`] seam the
//! controls are generic over (`X`), and the share code implements it (see
//! `photon-bevy`'s `share::control`). The controls call the seam where a request, the call's tick or
//! a leave touches a share, report what it fills into [`ControlsStatus`], and tell the media
//! pipeline when a share ended.

use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_matrixrtc::share_mark::ShareMark;
use photon_platform::call_media::{
    CallMediaBackend, CameraView, MediaWriter, ParticipantId, TrackKind, TransportStats,
};
use photon_platform::capture::{AudioFrameSink, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{AudioDeviceError, AudioDevices, CameraBackend, CameraError};
use photon_platform::ScreenInput;
use photon_platform::{AudioScope, MaybeSend, StreamActivity};
use photon_types::MediaDevice;
use photon_api::share_cut::{ShareCut, SharePart, ShareSends};
use photon_api::strings::MessageId;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

use crate::voice::NoisyMic;
use crate::voice::Overheard;

use super::stage::Speakers;
use super::door::DoorChange;
use super::indicator::ShareIndicator;
use crate::voice::SilentMic;
use crate::voice::VoiceControl;
use super::screen_control::ControlRequest;
use super::session::{CallSession, CallSessionError, LeaveReport, MembershipPort};
use super::watch_together::WatchRequest;

/// What the user asked of the call controls. A UI writes these; whatever owns the
/// [`CallControls`] applies them with [`CallControls::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallControlRequest {
    /// Unmuting while deafened ends that too, as nobody talks with people they cannot hear.
    SetMuted(bool),
    /// Hear nobody and mute the microphone, or hear everybody again and put the microphone
    /// back as it was.
    SetDeafened(bool),
    /// Say what the call is about; empty takes it away.
    SetTopic(String),
    /// Lock the call, open it, or let somebody in.
    ChangeDoor(DoorChange),
    SetCameraOn(bool),
    /// `None` is the system default input.
    ChangeMicrophone(Option<String>),
    /// `None` is the system default camera.
    ChangeCamera(Option<String>),
    /// Look up the microphones and cameras to pick from, into [`ControlsStatus::microphones`]
    /// and [`ControlsStatus::cameras`].
    ListDevices,
    /// Ask the platform for a monitor or window and share it, with its audio when it has any.
    StartScreenShare,
    /// Share the stream another app sends (OBS over WHIP): listen for it, and go live once it
    /// sends a picture. [`CallControlRequest::StopScreenShare`] stops the wait or the share.
    StartStreamShare,
    StopScreenShare,
    /// Look up the sounds that can be shared with no picture, into
    /// [`ControlsStatus::share_sounds`].
    ListShareSounds,
    /// Share the camera with this id, of [`ControlsStatus::cameras`], as a screen is shared.
    /// [`CallControlRequest::StopScreenShare`] ends it.
    StartCameraShare(String),
    /// Share this sound by itself, with no picture. [`CallControlRequest::StopScreenShare`]
    /// ends it.
    StartSoundShare(AudioScope),
    /// Say how much of the share goes out.
    CutShare(CutShare),
    /// Switch what the live share's audio carries to one of
    /// [`ControlsStatus::screen_audio_choices`].
    SetShareAudio(AudioScope),
    /// Send nothing new of the live share, or go on. Ignored while nothing is shared.
    SetSharePaused(bool),
    /// Turn "Follow active tab" on or off: while on, a share of one application stream moves
    /// to whichever stream of that application is playing.
    SetFollowActiveTab(bool),
    /// Play every device of `user_id` at `percent` of its level; 100 is as sent.
    SetVolume {
        user_id: String,
        percent: u16,
    },
    /// Play `user_id`'s screen-share audio at `percent` of its level, apart from their voice.
    SetShareVolume {
        user_id: String,
        percent: u16,
    },
    /// Show everybody in the call what the user drew on a shared screen.
    MarkShare(ShareMark),
    /// Controlling a shared screen, or letting somebody.
    ControlScreen(ControlRequest),
    /// Show and hear `user_id`'s screen share, or stop. A share is hidden until watched.
    WatchShare {
        user_id: String,
        watched: bool,
    },
    /// Show `user_id`'s screen share without its sound for a moment, or stop.
    PreviewShare {
        user_id: String,
        on: bool,
    },
    /// Receive the paused `track` of `user_id` again, on each of their devices.
    RetryPaused {
        user_id: String,
        track: TrackKind,
    },
    /// How much of each remote camera is needed, from how the GUI's tiles stand on screen. A
    /// camera not named is needed in full.
    SetCameraViews(Vec<(ParticipantId, CameraView)>),
    /// Ask `user_id` to mute their microphone. The call owner sends it.
    AskToMute {
        user_id: String,
    },
    /// Take `user_id` out of the call. The call owner sends it.
    TakeOut {
        user_id: String,
    },
    /// Show a video to everybody in the call, or watch the one shown. The call owner sends it.
    WatchTogether(WatchRequest),
    /// Let go of the asks to mute without muting. The call owner keeps them.
    DismissMuteAsks,
    /// Hear nobody but these people. Whoever is not among them sends nothing. The call owner
    /// keeps them.
    SetSpeakers(Speakers),
    /// The host's network changed. Not the user's ask: the network watch sends it so a call
    /// that lost the SFU tries again on the new network at once. The call owner handles it.
    NetworkChanged,
    Leave,
}

/// A change to how much of the screen share goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutShare {
    /// The share started next sends nothing until it is told what. A share that is live
    /// already goes on, and a part of it is marked.
    Hold,
    /// Begin marking a part of the share, or stop without a change.
    Choose(bool),
    /// Send this part, or all of it.
    Send(Option<SharePart>),
}

impl CutShare {
    /// `cut` after this, `live` being whether the share is up.
    #[must_use]
    pub const fn apply(self, cut: ShareCut, live: bool) -> ShareCut {
        match self {
            Self::Hold if live => ShareCut {
                choosing: true,
                ..cut
            },
            Self::Hold => ShareCut {
                sends: ShareSends::Nothing,
                choosing: true,
            },
            Self::Choose(choosing) => ShareCut { choosing, ..cut },
            Self::Send(part) => ShareCut {
                sends: match part {
                    Some(part) => ShareSends::Part(part),
                    None => ShareSends::Whole,
                },
                choosing: false,
            },
        }
    }
}

/// What the controls show right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ControlsStatus {
    /// Microphone is capturing and published.
    pub microphone_live: bool,
    /// The user talks although the microphone is muted; see [`CallControls::overhear`].
    pub talking_muted: bool,
    /// Nobody is heard, and the microphone is muted with it.
    pub deafened: bool,
    /// The live microphone has given only silence since it opened; see [`SilentMic`].
    pub microphone_silent: bool,
    /// The live microphone sends steady noise; see [`NoisyMic`].
    pub microphone_noisy: bool,
    /// Why the microphone last failed to start or change, until it next starts, is muted or
    /// deafened, or the call is left.
    pub microphone_failure: Option<DeviceFailure>,
    pub camera_live: bool,
    /// Why the camera last failed to start or change, until it next starts or is turned off.
    pub camera_failure: Option<DeviceFailure>,
    /// A screen share is capturing and published.
    pub screen_live: bool,
    /// The live share is paused: the others keep the last picture and hear nothing of it.
    pub screen_paused: bool,
    /// What the live share carries, as the user is told; `None` while nothing is shared.
    pub screen_indicator: Option<ShareIndicator>,
    /// How much of the live share goes out.
    pub screen_cut: ShareCut,
    /// Why the last start of a share did not happen, until the next start or stop.
    pub screen_error: Option<String>,
    /// What the live share's audio may be switched to, [`AudioScope::NoAudio`] first; empty
    /// while nothing is shared.
    pub screen_audio_choices: Vec<AudioScope>,
    /// The sounds found by the last [`CallControlRequest::ListShareSounds`] that can be shared
    /// with no picture; `None` where sound cannot be shared by itself.
    pub share_sounds: Option<Vec<StreamActivity>>,
    /// "Follow active tab" is on. Kept across shares.
    pub follow_active_tab: bool,
    /// The user is choosing what to share.
    pub screen_picking: bool,
    /// A stream share was asked for and the stream has not sent a picture yet.
    pub stream_waiting: bool,
    /// The call can share a stream from another app (OBS), so the UI may offer it.
    pub stream_offered: bool,
    /// The live stream share is decoded and re-encoded because the call refused its codec,
    /// which costs what passing it through saves.
    pub stream_transcoded: bool,
    pub microphone_device: Option<String>,
    pub camera_device: Option<String>,
    /// The microphones found by the last [`CallControlRequest::ListDevices`].
    pub microphones: Vec<MediaDevice>,
    /// The cameras found by the last [`CallControlRequest::ListDevices`].
    pub cameras: Vec<MediaDevice>,
}

/// A device that did not start or change, for the person to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFailure {
    /// What to tell the person; the causes behind it are only logged.
    pub message: MessageId,
    /// Which failure of the call this is, so the same one twice can be shown twice.
    pub number: u32,
}

/// Why a control failed. One variant per failure site; `E` is what the share seam reports.
#[derive(Debug, Error)]
pub enum ControlsError<E>
where
    E: std::error::Error + 'static,
{
    #[error("opening the microphone {device:?} failed")]
    Microphone {
        device: Option<String>,
        #[source]
        source: AudioDeviceError,
    },
    #[error("opening the camera {device:?} failed")]
    Camera {
        device: Option<String>,
        #[source]
        source: CameraError,
    },
    #[error("cannot {operation} {track:?} in the call")]
    Session {
        operation: &'static str,
        track: TrackKind,
        #[source]
        source: CallSessionError,
    },
    #[error(transparent)]
    Share(E),
    #[error("leaving the call failed")]
    Leave(#[source] CallSessionError),
}

/// What a share's end tells the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareChange {
    Unchanged,
    /// Only the share's audio ended; its picture goes on.
    AudioEnded,
    /// The whole share ended.
    Ended,
}

/// What the call controls read and set on a share without touching the call: the part of the
/// seam that needs no session.
pub trait ShareState: MaybeSend {
    /// What starting or changing a share can fail with, named by cause.
    type Error: std::error::Error + MaybeSend + 'static;

    /// Writes what the share shows into `status`: the live flag, indicator, error, audio
    /// choices, "Follow active tab" and the stream flags.
    fn fill_status(&self, status: &mut ControlsStatus);

    /// Sets, or with `None` clears, the share error [`Self::fill_status`] reports.
    fn set_error(&mut self, error: Option<String>);

    /// Turns "Follow active tab" on or off.
    fn set_follow_active_tab(&mut self, on: bool);

    /// Looks up the sounds that can be shared by themselves, for [`Self::fill_status`].
    fn list_sounds(&mut self) -> impl Future<Output = ()> + MaybeSend;

    /// One poll of "Follow active tab", run on the call's 1 s tick. Whether the share moved.
    fn follow_audio(&mut self, now: Duration) -> impl Future<Output = bool> + MaybeSend;

    /// Waits until the user has chosen what to share, or has cancelled; forever while nobody is
    /// choosing. Dropping the wait loses nothing.
    fn screen_picked(&mut self) -> impl Future<Output = ()> + MaybeSend {
        std::future::pending()
    }

    /// The mouse and keyboard of the monitor being shared; `None` when it is not a whole one,
    /// or they cannot be used from here.
    fn input(&self) -> Option<Arc<dyn ScreenInput>> {
        None
    }
}

/// Where the call controls hand a screen share over.
///
/// Everything a share holds and does lives behind it, so the controls need no capture, picker
/// or indicator of their own. Static dispatch: [`CallControls`] is generic over the
/// implementation, and over the call's media, grant and membership types the share publishes
/// through.
pub trait ShareControl<M, G, S>: ShareState
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    /// Ends what a reconnect could not put back: without the screen track the whole share
    /// ends, without only its audio the picture goes on.
    fn end_if_not_restored(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ShareChange> + MaybeSend;

    /// Ends the share if its source has gone (the window closed, the portal session or the
    /// stream ended).
    fn end_if_gone(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = ShareChange> + MaybeSend;

    /// Asks the platform what to share and shares it. Nothing happens while a share is live or
    /// the user is still choosing. When the choice takes the user time, this returns at once and
    /// the share goes live on a later [`Self::start_screen_if_picked`], so the call goes on.
    fn start_screen(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = Result<(), <Self as ShareState>::Error>> + MaybeSend;

    /// Shares what the user has chosen since [`Self::start_screen`]. `None` while there is no
    /// choice to act on.
    fn start_screen_if_picked(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = Option<Result<(), <Self as ShareState>::Error>>> + MaybeSend {
        std::future::ready(None)
    }

    /// Shares what `device` of `cameras` films. Nothing happens while a share is live.
    fn start_camera<C: CameraBackend>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        cameras: &C,
        device: &MediaDevice,
    ) -> impl Future<Output = Result<(), <Self as ShareState>::Error>> + MaybeSend;

    /// Shares the sound `scope` names, with no picture. Nothing happens while a share is live.
    fn start_sound(
        &mut self,
        session: &mut CallSession<M, G, S>,
        scope: AudioScope,
    ) -> impl Future<Output = Result<(), <Self as ShareState>::Error>> + MaybeSend;

    /// Opens the stream provider and shows what will go out; the share goes live on a later
    /// [`Self::start_stream_if_ready`].
    fn start_stream(
        &mut self,
    ) -> impl Future<Output = Result<(), <Self as ShareState>::Error>> + MaybeSend;

    /// Publishes a waiting stream share once the stream sent a picture. Whether anything
    /// changed.
    fn start_stream_if_ready(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> impl Future<Output = bool> + MaybeSend;

    /// Switches what the live share's audio carries.
    fn set_audio(
        &mut self,
        session: &mut CallSession<M, G, S>,
        scope: AudioScope,
    ) -> impl Future<Output = Result<(), <Self as ShareState>::Error>> + MaybeSend;

    /// Ends the share the user started. Nothing to do when none is live.
    fn stop(&mut self, session: &mut CallSession<M, G, S>) -> impl Future<Output = ()> + MaybeSend;

    /// [`Self::stop`], and stops listening for a stream, as the call is being left.
    fn leave(&mut self, session: &mut CallSession<M, G, S>)
    -> impl Future<Output = ()> + MaybeSend;
}

/// An error and its causes on one line, for a status the UI or a harness reads.
#[must_use]
pub fn error_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(inner) = cause {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        cause = inner.source();
    }
    text
}

/// What to tell the person about a microphone that did not start.
const fn microphone_failure_message<E>(error: &ControlsError<E>) -> MessageId
where
    E: std::error::Error + 'static,
{
    let ControlsError::Microphone { source, .. } = error else {
        return MessageId::MicrophoneDidNotStart;
    };
    microphone_error_message(source)
}

/// What to tell the person about a camera that did not start.
const fn camera_failure_message<E>(error: &ControlsError<E>) -> MessageId
where
    E: std::error::Error + 'static,
{
    let ControlsError::Camera { source, .. } = error else {
        return MessageId::CameraNotSent;
    };
    camera_error_message(source)
}

/// What to tell the person about a microphone that did not open.
pub(crate) const fn microphone_error_message(error: &AudioDeviceError) -> MessageId {
    match error {
        AudioDeviceError::PermissionDenied => MessageId::MicrophoneNotAllowed,
        AudioDeviceError::NotFound { .. } => MessageId::MicrophoneNotFound,
        AudioDeviceError::Busy { .. } => MessageId::MicrophoneInUse,
        AudioDeviceError::Unsupported { .. } => MessageId::MicrophoneUnsupported,
        AudioDeviceError::Backend { .. } => MessageId::MicrophoneDidNotStart,
    }
}

/// What to tell the person about a camera that did not open.
pub(crate) const fn camera_error_message(error: &CameraError) -> MessageId {
    match error {
        CameraError::PermissionDenied => MessageId::CameraNotAllowed,
        CameraError::NotFound { .. } => MessageId::CameraNotFound,
        CameraError::Busy { .. } => MessageId::CameraInUse,
        CameraError::Unsupported => MessageId::CameraUnsupported,
        CameraError::Backend { .. } => MessageId::CameraDidNotStart,
    }
}

/// What the call's media pipeline takes from the controls' owner: where encoded frames go,
/// and a way to read what the pipeline has done for the diagnostics line.
pub trait MediaTap: photon_platform::MaybeSend + photon_platform::MaybeSync {
    /// Point the pipeline at the transport's writer; `None` when there is no transport.
    /// Called again whenever the session may have changed it, so it must be cheap when the
    /// writer is the one already bound.
    fn bind(&self, writer: Option<Arc<dyn MediaWriter>>);

    /// Add the outbound counters the pipeline keeps to `stats`.
    fn add_stats(&self, stats: &mut TransportStats);

    /// The screen share stopped: forget its last picture so it is not sent again.
    fn share_ended(&self) {}

    /// Send this much of the screen share from now on, until it ends. Not optional: a pipeline
    /// that ignored it would send what the user kept back.
    fn cut_share(&self, cut: ShareCut);
}

/// The microphone while it is muted, for [`CallControls::overhear`].
#[derive(Default)]
enum Overhearing {
    #[default]
    Closed,
    /// Listening on `device`, until the capture is dropped.
    Open {
        device: Option<String>,
        _capture: CaptureHandle,
        heard: Overheard,
        talking: bool,
    },
    /// It did not open. Not tried again until the microphone was live.
    Failed,
}

impl Overhearing {
    const fn talking(&self) -> bool {
        matches!(self, Self::Open { talking: true, .. })
    }
}

/// How often a camera the system took away is tried again, once a second, before the call
/// says it is off. Another app needs a moment to let go of it.
const CAMERA_TRIES: u8 = 5;

/// One local source: the device it uses and, while live, its running capture.
#[derive(Debug, Default)]
struct Source {
    device: Option<String>,
    capture: Option<CaptureHandle>,
}

impl Source {
    const fn live(&self) -> bool {
        self.capture.is_some()
    }
}

pub struct CallControls<A, C, X> {
    audio: A,
    camera: C,
    audio_sink: AudioFrameSink,
    video_sink: VideoFrameSink,
    microphone: Source,
    microphone_failure: Option<DeviceFailure>,
    microphone_failures: u32,
    overhearing: Overhearing,
    /// While deafened, whether the microphone was live before.
    deafened: Option<bool>,
    silent_mic: SilentMic,
    noisy_mic: NoisyMic,
    camera_source: Source,
    /// While a camera that ended by itself is being reopened, how often that failed.
    camera_lost: Option<u8>,
    camera_failure: Option<DeviceFailure>,
    camera_failures: u32,
    media: Option<Arc<dyn MediaTap>>,
    microphones: Vec<MediaDevice>,
    cameras: Vec<MediaDevice>,
    share: X,
    share_cut: ShareCut,
    share_paused: bool,
}

impl<A: AudioDevices, C: CameraBackend, X: Default + ShareState> CallControls<A, C, X> {
    /// Nothing is capturing until [`Self::begin`] or an enabling control.
    #[must_use]
    pub fn new(
        audio: A,
        camera: C,
        audio_sink: AudioFrameSink,
        video_sink: VideoFrameSink,
    ) -> Self {
        Self::with_share(audio, camera, audio_sink, video_sink, X::default())
    }
}

impl<A: AudioDevices, C: CameraBackend, X: ShareState> CallControls<A, C, X> {
    /// [`CallControls::new`] over a share seam of the caller's choosing.
    #[must_use]
    pub fn with_share(
        audio: A,
        camera: C,
        audio_sink: AudioFrameSink,
        video_sink: VideoFrameSink,
        share: X,
    ) -> Self {
        let silent_mic = SilentMic::default();
        Self {
            audio,
            camera,
            audio_sink: silent_mic.listening(audio_sink),
            video_sink,
            microphone: Source::default(),
            microphone_failure: None,
            microphone_failures: 0,
            overhearing: Overhearing::Closed,
            silent_mic,
            noisy_mic: NoisyMic::default(),
            camera_source: Source::default(),
            camera_lost: None,
            deafened: None,
            camera_failure: None,
            camera_failures: 0,
            media: None,
            microphones: Vec::new(),
            cameras: Vec::new(),
            share,
            share_cut: ShareCut::default(),
            share_paused: false,
        }
    }

    /// Start on this microphone and camera; `None` is the system default.
    #[must_use]
    pub fn with_devices(mut self, microphone: Option<String>, camera: Option<String>) -> Self {
        self.microphone.device = microphone;
        self.camera_source.device = camera;
        self
    }

    /// The share seam, for whoever started a share to hand it over.
    pub const fn share(&self) -> &X {
        &self.share
    }

    /// The share seam, mutably.
    pub const fn share_mut(&mut self) -> &mut X {
        &mut self.share
    }

    /// Have `tap` told where frames go, and asked for counters. The sinks given to
    /// [`CallControls::new`] are expected to feed the same pipeline.
    #[must_use]
    pub fn with_media_tap(mut self, tap: Arc<dyn MediaTap>) -> Self {
        self.media = Some(tap);
        self
    }

    /// Points the media pipeline at the session's current transport. Cheap, so the call loop
    /// repeats it and a reconnect's new transport is picked up.
    pub fn sync_media<M, G, S>(&self, session: &CallSession<M, G, S>)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if let Some(tap) = &self.media {
            tap.bind(session.media_writer());
        }
    }

    /// Adds the media pipeline's counters to `stats`.
    pub fn add_media_stats(&self, stats: &mut TransportStats) {
        if let Some(tap) = &self.media {
            tap.add_stats(stats);
        }
    }

    #[must_use]
    pub fn status(&self) -> ControlsStatus
    where
        X: ShareState,
    {
        let mut status = ControlsStatus {
            microphone_live: self.microphone.live(),
            talking_muted: self.overhearing.talking(),
            deafened: self.deafened.is_some(),
            microphone_silent: self.microphone.live()
                && self.silent_mic.is_silent(self.microphone.device.as_ref()),
            microphone_noisy: self.microphone.live() && self.noisy_mic.is_noisy(),
            microphone_failure: self.microphone_failure.clone(),
            camera_live: self.camera_on(),
            camera_failure: self.camera_failure.clone(),
            microphone_device: self.microphone.device.clone(),
            camera_device: self.camera_source.device.clone(),
            microphones: self.microphones.clone(),
            cameras: self.cameras.clone(),
            screen_cut: self.share_cut,
            ..ControlsStatus::default()
        };
        self.share.fill_status(&mut status);
        status.screen_paused = self.share_paused;
        status
    }

    /// Whether this device sends sound or a picture, or will as soon as a stream it waits for
    /// is there.
    #[must_use]
    pub fn sends(&self) -> bool
    where
        X: ShareState,
    {
        let mut share = ControlsStatus::default();
        self.share.fill_status(&mut share);
        self.microphone.live()
            || self.camera_on()
            || share.screen_live
            || share.screen_picking
            || share.stream_waiting
    }

    /// The mouse and keyboard somebody may be let use: those of the monitor shared, while all
    /// of it goes out, so that whoever uses them sees what they do.
    #[must_use]
    pub fn screen_input(&self) -> Option<Arc<dyn ScreenInput>>
    where
        X: ShareState,
    {
        let seen = !self.share_paused && self.share_cut.sends == ShareSends::Whole;
        seen.then(|| self.share.input()).flatten()
    }

    /// Ends what a reconnect could not put back: without the screen track the whole share ends,
    /// without only its audio the picture goes on. The end is reported in
    /// [`ControlsStatus::screen_error`]. Returns whether anything ended.
    pub async fn end_share_if_not_restored<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> bool
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        let change = self.share.end_if_not_restored(session).await;
        if change == ShareChange::Ended {
            self.share_ended(session);
        }
        change != ShareChange::Unchanged
    }

    /// Ends the share if its source has gone (the window closed, the portal session or the
    /// `PipeWire` stream ended): stops the capture and unpublishes the screen tracks, and the
    /// call stays up. A source that says why it ended has its reason put in
    /// [`ControlsStatus::screen_error`]. Returns whether a share ended, so the caller can
    /// report.
    pub async fn end_share_if_gone<M, G, S>(&mut self, session: &mut CallSession<M, G, S>) -> bool
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        let change = self.share.end_if_gone(session).await;
        if change == ShareChange::Ended {
            self.share_ended(session);
        }
        change != ShareChange::Unchanged
    }

    /// See [`ShareState::screen_picked`].
    pub async fn screen_picked(&mut self)
    where
        X: ShareState,
    {
        self.share.screen_picked().await;
    }

    /// Starts the screen share the user has chosen a source for, or reports in
    /// [`ControlsStatus::screen_error`] why there is none. Returns whether anything changed, so
    /// the caller can report.
    pub async fn start_screen_share_if_picked<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> bool
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        let Some(started) = self.share.start_screen_if_picked(session).await else {
            return false;
        };
        self.screen_share_started(session, &started);
        true
    }

    fn screen_share_started<M, G, S>(
        &mut self,
        session: &CallSession<M, G, S>,
        started: &Result<(), X::Error>,
    ) where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareState,
    {
        self.share
            .set_error(started.as_ref().err().map(|error| error_chain(error)));
        if started.is_err() {
            // No share came of it, so what it was to send is not the next one's.
            self.share_ended(session);
        }
    }

    /// Publishes a waiting stream share once the stream has sent a picture, or reports the
    /// stream ending or the call refusing it in [`ControlsStatus::screen_error`]. Returns
    /// whether anything changed, so the caller can report.
    pub async fn start_stream_share_if_ready<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> bool
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        self.share.start_stream_if_ready(session).await
    }

    /// One poll of "Follow active tab"; run on the call's 1 s tick. Returns whether the share
    /// moved.
    pub async fn follow_share_audio(&mut self, now: Duration) -> bool
    where
        X: ShareState,
    {
        self.share.follow_audio(now).await
    }

    /// Listens on the muted microphone while `wanted`, and stops otherwise; run on the call's
    /// 1 s tick. Returns whether [`ControlsStatus::talking_muted`] changed. Someone deafened
    /// has turned away from the call, so they are not listened to.
    pub async fn overhear(&mut self, wanted: bool, others_talking: bool) -> bool {
        let before = self.overhearing.talking();
        if !wanted || self.microphone.live() || self.deafened.is_some() {
            self.overhearing = Overhearing::Closed;
            return before;
        }
        match &mut self.overhearing {
            Overhearing::Open {
                device,
                heard,
                talking,
                ..
            } if *device == self.microphone.device => {
                *talking = heard.read(others_talking);
                return *talking != before;
            }
            Overhearing::Failed => return false,
            Overhearing::Open { .. } | Overhearing::Closed => {}
        }
        // The old device first, as the new one may be the same hardware under another name.
        self.overhearing = Overhearing::Closed;
        let (heard, device) = (Overheard::default(), self.microphone.device.clone());
        self.overhearing = match self.audio.start_capture(device.clone(), heard.sink()).await {
            Ok(capture) => Overhearing::Open {
                device,
                _capture: capture,
                heard,
                talking: false,
            },
            Err(error) => {
                tracing::warn!(error = %error_chain(&error), "cannot listen for talking while muted");
                Overhearing::Failed
            }
        };
        before
    }

    /// Looks whether the live microphone gives only silence; run on the call's 1 s tick. With
    /// something `upstream` that processes it the silence may be a noise gate's, so nothing is
    /// said then. Returns whether [`ControlsStatus::microphone_silent`] changed.
    pub fn check_microphone(&mut self, upstream: bool, now: Duration) -> bool {
        let live = self.microphone.live() && !upstream;
        let device = live.then(|| self.microphone.device.clone());
        self.silent_mic.look(device, now)
    }

    /// Looks whether the live microphone sends steady noise; run on the call's 1 s tick. Music
    /// is sent as it sounds, noise and all, so nothing is said of it. Returns whether
    /// [`ControlsStatus::microphone_noisy`] changed.
    pub fn check_noise(&mut self, voice: &VoiceControl) -> bool {
        let quietest = voice.noise().take();
        let told = self.microphone.live() && !voice.voice().music();
        self.noisy_mic.look(quietest.filter(|_| told))
    }

    /// Ends the share the user started. Nothing to do when none is live.
    pub async fn stop_screen_share<M, G, S>(&mut self, session: &mut CallSession<M, G, S>)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        self.share.stop(session).await;
        self.share_ended(session);
    }

    /// Send as much of the share as `change` says.
    fn cut_share<M, G, S>(&mut self, session: &CallSession<M, G, S>, change: CutShare)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareState,
    {
        let live = self.status().screen_live;
        self.share_cut = change.apply(self.share_cut, live);
        tracing::info!(live, cut = ?self.share_cut, "how much of the screen share goes out");
        session.cut_share(self.share_cut.sends != ShareSends::Whole);
        if let Some(tap) = &self.media {
            tap.cut_share(self.share_cut);
        }
    }

    /// The media pipeline forgets the share's last picture. A pause ends with the share, and the
    /// next one is whole again.
    fn share_ended<M, G, S>(&mut self, session: &CallSession<M, G, S>)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        self.share_cut = ShareCut::default();
        // The next share starts running.
        self.share_paused = false;
        session.pause_share(false);
        session.cut_share(false);
        if let Some(tap) = &self.media {
            tap.share_ended();
        }
    }

    /// Looks up the microphones and cameras. A kind the platform will not list is left empty
    /// and logged; nothing that is capturing changes.
    pub async fn list_devices(&mut self) {
        self.microphones = self.audio.list_inputs().await.unwrap_or_else(|error| {
            tracing::warn!(%error, "listing microphones failed");
            Vec::new()
        });
        self.cameras = self.camera.list().await.unwrap_or_else(|error| {
            tracing::warn!(%error, "listing cameras failed");
            Vec::new()
        });
        tracing::info!(
            microphones = self.microphones.len(),
            cameras = self.cameras.len(),
            "devices listed"
        );
    }

    /// Starts capture for every local track the session published on join, so what is sent
    /// matches what the session lists. A track whose capture fails is unpublished again.
    ///
    /// # Errors
    /// The first failure; the other source is still attempted first.
    pub async fn begin<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        // Before any capture starts, so the first frames have somewhere to go.
        self.sync_media(session);
        let published = |kind| session.published().iter().any(|(k, _)| *k == kind);
        let (want_mic, want_camera) = (
            published(TrackKind::Microphone),
            published(TrackKind::Camera),
        );
        let mut first = None;
        if want_mic && let Err(error) = self.begin_microphone(session).await {
            // A track nobody captures for would send silence; take it down.
            let cleanup = unpublish(session, TrackKind::Microphone).await.err();
            first = Some(error);
            first = first.or(cleanup);
        }
        if want_camera && let Err(error) = self.begin_camera(session).await {
            let cleanup = unpublish(session, TrackKind::Camera).await.err();
            first = first.or(Some(error)).or(cleanup);
        }
        first.map_or(Ok(()), Err)
    }

    /// Starts the microphone the call was given. It was picked in an earlier call or run, so
    /// one that does not open now gives way to the system default.
    async fn begin_microphone<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let started = self.start_microphone(session).await;
        if let Err(error @ ControlsError::Microphone { source, .. }) = &started
            && !matches!(source, AudioDeviceError::PermissionDenied)
            && self.microphone.device.take().is_some()
        {
            tracing::warn!(error = %error_chain(error), "using the default microphone instead");
            let retried = self.start_microphone(session).await;
            self.note_microphone(&retried);
            return retried;
        }
        self.note_microphone(&started);
        started
    }

    /// [`Self::begin_microphone`], for the camera.
    async fn begin_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if self.camera_source.device.is_some() {
            match self.start_camera(session).await {
                Err(error @ ControlsError::Camera { .. }) => {
                    tracing::warn!(error = %error_chain(&error), "using the default camera instead");
                    self.camera_source.device = None;
                }
                started => {
                    self.note_camera(&started);
                    return started;
                }
            }
        }
        self.set_camera_on(session, true).await
    }

    /// Mutes or unmutes: stops or starts microphone capture and its track. The call stays up.
    ///
    /// # Errors
    /// [`ControlsError`] when the device will not open or the transport refuses; the
    /// microphone is then not live.
    pub async fn set_muted<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        muted: bool,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if muted {
            self.microphone_failure = None;
            return self.stop_microphone(session).await;
        }
        if self.deafened.take().is_some() {
            session.set_deafened(false);
        }
        let started = self.start_microphone(session).await;
        self.note_microphone(&started);
        started
    }

    /// Deafens: plays nobody and mutes the microphone. Undoing it plays everybody again and
    /// unmutes only a microphone that was live before.
    ///
    /// # Errors
    /// As [`Self::set_muted`]. What is heard has changed all the same.
    pub async fn set_deafened<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        deafened: bool,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if deafened == self.deafened.is_some() {
            return Ok(());
        }
        session.set_deafened(deafened);
        if deafened {
            self.deafened = Some(self.microphone.live());
            self.microphone_failure = None;
            return self.stop_microphone(session).await;
        }
        if self.deafened.take() == Some(true) {
            let started = self.start_microphone(session).await;
            self.note_microphone(&started);
            return started;
        }
        Ok(())
    }

    /// Turns the camera on or off: starts or stops capture and its track.
    ///
    /// # Errors
    /// As [`Self::set_muted`].
    pub async fn set_camera_on<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        on: bool,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if !on {
            self.camera_failure = None;
            return self.stop_camera(session).await;
        }
        let started = self.start_camera(session).await;
        self.note_camera(&started);
        started
    }

    /// Whether the camera is on, also while it is being reopened.
    const fn camera_on(&self) -> bool {
        self.camera_source.live() || self.camera_lost.is_some()
    }

    /// Reopens a camera that ended by itself, such as one a phone took away while it was
    /// locked. Call it about once a second. Returns whether [`Self::status`] changed.
    pub async fn reopen_lost_camera<M, G, S>(&mut self, session: &mut CallSession<M, G, S>) -> bool
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let ended = self.camera_source.capture.as_ref();
        if ended.is_some_and(CaptureHandle::source_ended) {
            tracing::info!("the camera ended by itself, reopening it");
            // Closed before the next one opens: the device may allow only one at a time.
            self.camera_source.capture = None;
            self.camera_lost = Some(0);
        }
        let Some(failed) = self.camera_lost else {
            return false;
        };
        let device = self.camera_source.device.clone();
        let error = match open_camera(&self.camera, &self.video_sink, device).await {
            Ok(capture) => {
                self.camera_source.capture = Some(capture);
                self.camera_lost = None;
                let published = self.republish_camera(session).await;
                if let Err(error) = &published {
                    tracing::warn!(error = %error_chain(error), "sending the reopened camera failed");
                }
                self.note_camera(&published);
                return true;
            }
            Err(error) => error,
        };
        let failed = failed.saturating_add(1);
        tracing::warn!(error = %error_chain(&error), failed, "reopening the camera failed");
        let refused = matches!(
            &error,
            ControlsError::Camera {
                source: CameraError::PermissionDenied,
                ..
            }
        );
        if failed < CAMERA_TRIES && !refused {
            self.camera_lost = Some(failed);
            return false;
        }
        if let Err(error) = self.stop_camera(session).await {
            tracing::warn!(error = %error_chain(&error), "ending the lost camera failed");
        }
        self.note_camera(&Err(error));
        true
    }

    /// Switches the microphone to `device`. While muted this only remembers the choice for
    /// the next unmute. While live the new device opens first; if it fails the old one keeps
    /// running. Then the track is republished.
    ///
    /// # Errors
    /// [`ControlsError`]; after a failed republish the microphone is not live.
    pub async fn change_microphone<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        device: Option<String>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if !self.microphone.live() {
            // Nothing opens, so nothing is told: the failure stands until the microphone starts.
            self.microphone.device = device;
            return Ok(());
        }
        let changed = self.switch_microphone(session, device).await;
        self.note_microphone(&changed);
        changed
    }

    async fn switch_microphone<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        device: Option<String>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let capture = open_microphone(&self.audio, &self.audio_sink, device.clone()).await?;
        // Unpublish first so a failed switch does not leave two tracks sending.
        unpublish(session, TrackKind::Microphone).await?;
        self.microphone = Source {
            device,
            capture: Some(capture),
        };
        self.publish_or_stop_microphone(session).await
    }

    /// Switches the camera to `device`; see [`Self::change_microphone`].
    ///
    /// # Errors
    /// As [`Self::change_microphone`].
    pub async fn change_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        device: Option<String>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let changed = self.switch_camera(session, device).await;
        self.note_camera(&changed);
        changed
    }

    async fn switch_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        device: Option<String>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if !self.camera_source.live() {
            self.camera_source.device = device;
            return Ok(());
        }
        let capture = open_camera(&self.camera, &self.video_sink, device.clone()).await?;
        unpublish(session, TrackKind::Camera).await?;
        self.camera_source = Source {
            device,
            capture: Some(capture),
        };
        self.publish_or_stop_camera(session).await
    }

    /// Sends a newly opened camera as a new track.
    async fn republish_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if let Err(error) = unpublish(session, TrackKind::Camera).await {
            self.camera_source.capture = None;
            return Err(error);
        }
        self.publish_or_stop_camera(session).await
    }

    /// Keeps why the microphone failed for [`ControlsStatus::microphone_failure`], or forgets it.
    fn note_microphone(&mut self, outcome: &Result<(), ControlsError<X::Error>>) {
        self.microphone_failure = outcome.as_ref().err().map(|error| {
            self.microphone_failures = self.microphone_failures.wrapping_add(1);
            DeviceFailure {
                message: microphone_failure_message(error),
                number: self.microphone_failures,
            }
        });
    }

    /// Keeps why the camera failed for [`ControlsStatus::camera_failure`], or forgets it.
    fn note_camera(&mut self, outcome: &Result<(), ControlsError<X::Error>>) {
        self.camera_failure = outcome.as_ref().err().map(|error| {
            self.camera_failures = self.camera_failures.wrapping_add(1);
            DeviceFailure {
                message: camera_failure_message(error),
                number: self.camera_failures,
            }
        });
    }

    /// Stops both captures, then leaves through [`CallSession::leave`].
    ///
    /// # Errors
    /// [`ControlsError::Leave`] when there is nothing to leave; the captures are stopped
    /// regardless.
    pub async fn leave<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        now: Duration,
    ) -> Result<LeaveReport, ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        self.microphone.capture = None;
        self.overhearing = Overhearing::Closed;
        self.camera_source.capture = None;
        self.camera_lost = None;
        self.camera_failure = None;
        self.microphone_failure = None;
        self.share.leave(session).await;
        self.share_ended(session);
        session.leave(now).await.map_err(ControlsError::Leave)
    }

    /// Runs one request. Only [`CallControlRequest::Leave`] yields a report.
    ///
    /// # Errors
    /// Whatever the control behind `request` returns.
    pub async fn apply<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        request: CallControlRequest,
        now: Duration,
    ) -> Result<Option<LeaveReport>, ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        match request {
            CallControlRequest::SetMuted(muted) => self.set_muted(session, muted).await,
            CallControlRequest::SetDeafened(on) => self.set_deafened(session, on).await,
            CallControlRequest::SetCameraOn(on) => self.set_camera_on(session, on).await,
            CallControlRequest::ChangeMicrophone(device) => {
                self.change_microphone(session, device).await
            }
            CallControlRequest::ChangeCamera(device) => self.change_camera(session, device).await,
            CallControlRequest::ListDevices => {
                self.list_devices().await;
                Ok(())
            }
            CallControlRequest::StartScreenShare => {
                let started = self.share.start_screen(session).await;
                self.screen_share_started(session, &started);
                started.map_err(ControlsError::Share)
            }
            CallControlRequest::ListShareSounds => {
                self.share.list_sounds().await;
                Ok(())
            }
            CallControlRequest::StartCameraShare(id) => self.share_camera(session, &id).await,
            CallControlRequest::StartSoundShare(scope) => {
                let started = self.share.start_sound(session, scope).await;
                self.share
                    .set_error(started.as_ref().err().map(|error| error_chain(error)));
                started.map_err(ControlsError::Share)
            }
            CallControlRequest::CutShare(change) => {
                self.cut_share(session, change);
                Ok(())
            }
            CallControlRequest::StartStreamShare => self.start_stream_share(session).await,
            CallControlRequest::SetShareAudio(scope) => {
                let switched = self.share.set_audio(session, scope).await;
                self.share
                    .set_error(switched.as_ref().err().map(|error| error_chain(error)));
                switched.map_err(ControlsError::Share)
            }
            CallControlRequest::SetSharePaused(paused) => {
                if self.status().screen_live {
                    tracing::info!(paused, "screen share");
                    self.share_paused = paused;
                    session.pause_share(paused);
                }
                Ok(())
            }
            CallControlRequest::SetFollowActiveTab(on) => {
                self.share.set_follow_active_tab(on);
                Ok(())
            }
            CallControlRequest::StopScreenShare => {
                self.share.set_error(None);
                self.stop_screen_share(session).await;
                Ok(())
            }
            CallControlRequest::SetVolume { user_id, percent } => {
                session.set_volume(&user_id, percent);
                Ok(())
            }
            CallControlRequest::SetShareVolume { user_id, percent } => {
                session.set_share_volume(&user_id, percent);
                Ok(())
            }
            CallControlRequest::WatchShare { user_id, watched } => {
                session.watch_share(&user_id, watched).await;
                Ok(())
            }
            CallControlRequest::PreviewShare { user_id, on } => {
                session.preview_share(&user_id, on, now).await;
                Ok(())
            }
            CallControlRequest::RetryPaused { user_id, track } => {
                session.retry_paused(&user_id, track);
                Ok(())
            }
            CallControlRequest::SetCameraViews(views) => {
                session.set_camera_views(views);
                Ok(())
            }
            // The call owner runs these (`CallSession::network_changed`, `TopicControl::set`);
            // there is nothing for the controls themselves to do.
            CallControlRequest::NetworkChanged
            | CallControlRequest::SetSpeakers(_)
            | CallControlRequest::MarkShare(_)
            | CallControlRequest::ControlScreen(_)
            | CallControlRequest::SetTopic(_)
            | CallControlRequest::ChangeDoor(_)
            // The owner's as well: they are between people, not about this device's media.
            | CallControlRequest::AskToMute { .. }
            | CallControlRequest::TakeOut { .. }
            | CallControlRequest::WatchTogether(_)
            | CallControlRequest::DismissMuteAsks => Ok(()),
            CallControlRequest::Leave => return self.leave(session, now).await.map(Some),
        }
        .map(|()| None)
    }

    /// Takes in a stream another app sends as this device's share.
    async fn start_stream_share<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        let started = self.share.start_stream().await;
        self.share
            .set_error(started.as_ref().err().map(|error| error_chain(error)));
        if started.is_ok() {
            // A stream already connected on standby goes live now, not a tick later.
            self.share.start_stream_if_ready(session).await;
        }
        started.map_err(ControlsError::Share)
    }

    async fn start_microphone<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        // First, as some microphones open only once.
        self.overhearing = Overhearing::Closed;
        if !self.microphone.live() {
            let capture = open_microphone(
                &self.audio,
                &self.audio_sink,
                self.microphone.device.clone(),
            )
            .await?;
            self.microphone.capture = Some(capture);
        }
        self.publish_or_stop_microphone(session).await
    }

    /// Shares the camera with `id`, of those last looked up.
    async fn share_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
        id: &str,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
        X: ShareControl<M, G, S>,
    {
        let Some(device) = self.cameras.iter().find(|camera| camera.id == id) else {
            tracing::warn!("the camera to share is not among those found");
            return Ok(());
        };
        let started = self.share.start_camera(session, &self.camera, device).await;
        self.share
            .set_error(started.as_ref().err().map(|error| error_chain(error)));
        started.map_err(ControlsError::Share)
    }

    async fn stop_microphone<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        // Capture first: the audio must stop even if the transport then refuses.
        self.microphone.capture = None;
        unpublish(session, TrackKind::Microphone).await
    }

    async fn publish_or_stop_microphone<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let published = publish(session, TrackKind::Microphone).await;
        if published.is_err() {
            self.microphone.capture = None;
        }
        published
    }

    async fn start_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if !self.camera_source.live() {
            let capture = open_camera(
                &self.camera,
                &self.video_sink,
                self.camera_source.device.clone(),
            )
            .await?;
            self.camera_source.capture = Some(capture);
            self.camera_lost = None;
        }
        self.publish_or_stop_camera(session).await
    }

    async fn stop_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        self.camera_source.capture = None;
        self.camera_lost = None;
        unpublish(session, TrackKind::Camera).await
    }

    async fn publish_or_stop_camera<M, G, S>(
        &mut self,
        session: &mut CallSession<M, G, S>,
    ) -> Result<(), ControlsError<X::Error>>
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let published = publish(session, TrackKind::Camera).await;
        if published.is_err() {
            self.camera_source.capture = None;
        }
        published
    }
}

async fn publish<M, G, S, E>(
    session: &mut CallSession<M, G, S>,
    track: TrackKind,
) -> Result<(), ControlsError<E>>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    E: std::error::Error + 'static,
{
    session
        .publish(track)
        .await
        .map(|_id| ())
        .map_err(|source| ControlsError::Session {
            operation: "publish",
            track,
            source,
        })
}

async fn unpublish<M, G, S, E>(
    session: &mut CallSession<M, G, S>,
    track: TrackKind,
) -> Result<(), ControlsError<E>>
where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
    E: std::error::Error + 'static,
{
    session
        .unpublish(track)
        .await
        .map_err(|source| ControlsError::Session {
            operation: "unpublish",
            track,
            source,
        })
}

async fn open_microphone<A: AudioDevices, E: std::error::Error + 'static>(
    audio: &A,
    sink: &AudioFrameSink,
    device: Option<String>,
) -> Result<CaptureHandle, ControlsError<E>> {
    audio
        .start_capture(device.clone(), sink.clone())
        .await
        .map_err(|source| ControlsError::Microphone { device, source })
}

async fn open_camera<C: CameraBackend, E: std::error::Error + 'static>(
    camera: &C,
    sink: &VideoFrameSink,
    device: Option<String>,
) -> Result<CaptureHandle, ControlsError<E>> {
    camera
        .start(device.clone(), sink.clone())
        .await
        .map_err(|source| ControlsError::Camera { device, source })
}
