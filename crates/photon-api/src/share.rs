//! Screen share, OBS and WHIP (step 13).
//!
//! The core publishes the local share as part of [`crate::calls::CallVm`], because the call
//! task is the one owner of what is shared: [`crate::calls::CallVm::local_share`] while a
//! share is live, [`crate::calls::CallVm::share_prompt`] while the user has something to see
//! about a share that is not live. A GUI shows both through
//! [`crate::frontend::ScreenShareView`].
//!
//! No view-model carries the stream key. [`ObsEndpointVm`] carries the address OBS streams to
//! and whether the key exists; the key itself reaches the clipboard through the settings page's
//! copy action.

use std::sync::Arc;

use crate::calls::{Call, Joined};
use crate::frames::FrameTarget;
use crate::ids::UserId;
use crate::share_cut::{ShareCut, SharePart};
use crate::share_zoom::Point;

/// Starting and stopping the local share of a joined call, and what it carries.
///
/// Each takes the joined call, so no share can be asked for outside one; the outcome shows in
/// [`crate::calls::CallVm::local_share`] and [`crate::calls::CallVm::share_prompt`].
pub trait ShareApi: Sized {
    /// Ask the platform for a monitor or window and share it, with its audio when it has any.
    fn start_screen_share(&self, call: &Call<Joined>);

    /// Share `camera`, one of [`crate::calls::CallVm::share_cameras`], as a screen is shared: to
    /// show a whiteboard or a desk beside the user's own picture.
    fn share_camera(&self, call: &Call<Joined>, camera: &crate::calls::CallDevice);

    /// Look up the sounds that can be shared with no picture; they show in
    /// [`crate::calls::CallVm::share_sounds`].
    fn list_share_sounds(&self, call: &Call<Joined>);

    /// Share `sound`, one of [`crate::calls::CallVm::share_sounds`], with no picture beside it.
    fn share_sound(&self, call: &Call<Joined>, sound: &ShareSoundVm);

    /// As [`Self::start_screen_share`], for a part of what is picked: neither picture nor sound
    /// goes out until [`Self::send_share_part`] says which part.
    fn start_part_share(&self, call: &Call<Joined>);

    /// Begin marking another part of the live share, or stop without a change.
    /// [`ShareVm::cut`] says whether a part is being marked.
    fn choose_share_part(&self, call: &Call<Joined>, choosing: bool);

    /// Send only `part` of the live share, or all of it for `None`.
    fn send_share_part(&self, call: &Call<Joined>, part: Option<SharePart>);

    /// Share the stream another app sends (OBS over WHIP): listen for it, and go live once it
    /// sends a picture. Until then the call shows [`SharePromptVm::WaitingForStream`].
    fn start_stream_share(&self, call: &Call<Joined>);

    /// Stop the live share, or the wait for a stream.
    fn stop_share(&self, call: &Call<Joined>);

    /// Switch the live share's audio to the next of what it may carry, wrapping round to
    /// none. The core keeps the choices; [`ShareVm::audio_can_change`] says whether there
    /// is more than one.
    fn next_share_audio(&self, call: &Call<Joined>);

    /// Turn "Follow active tab" on or off. Kept across shares.
    fn set_follow_active_tab(&self, call: &Call<Joined>, on: bool);

    /// Draw `line` on the shared screen shown at `on`, for everybody in the call who has it on
    /// screen; one point points at a place. Points go from 0 to 1 across and down the picture.
    /// It fades by itself; [`crate::calls::CallVm::share_marks`] has what shows.
    fn mark_share(&self, call: &Call<Joined>, on: &FrameTarget, line: &[Point]);

    /// Pause the live share, or go on with it. The others keep the last picture meanwhile. A
    /// share always starts running.
    fn set_share_paused(&self, call: &Call<Joined>, paused: bool);

    /// Show and hear `user`'s share, or stop. A share another person sends is hidden until
    /// watched; [`crate::calls::CallVm::remote_shares`] says who is sharing and who is watched.
    fn watch_share(&self, call: &Call<Joined>, user: &UserId, watched: bool);

    /// Show `user`'s share without its sound, to look at before watching it, or stop. It ends
    /// by itself after a few seconds, when it is watched, and when another is previewed;
    /// [`crate::calls::CallVm::share_preview`] says whose is shown.
    fn preview_share(&self, call: &Call<Joined>, user: &UserId, on: bool);
}

/// A line, or a single point, that somebody drew on a shared screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareMarkVm {
    pub by: UserId,
    /// Where the screen it is on shows: the user's own preview, for one on their own share.
    pub on: FrameTarget,
    /// From 0 to 1 across and down the picture.
    pub line: Arc<[Point]>,
}

/// A place on a picture is never NaN, so equal lines are equal.
impl Eq for ShareMarkVm {}

/// Another person's screen share in the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteShareVm {
    pub user: UserId,
    /// This user chose to watch it; until then nothing of it is shown or played.
    pub watching: bool,
    /// There is no picture to watch, only sound to listen to.
    pub sound_only: bool,
}

/// A sound that can be shared with no picture: what one application plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareSoundVm {
    /// Tells it from the others of the same list.
    pub id: Arc<str>,
    /// The application, and what it plays when it says so.
    pub name: Arc<str>,
    /// It plays now, rather than being paused.
    pub playing: bool,
}

/// Which picture the local share sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedVideo {
    Monitor {
        name: Arc<str>,
    },
    Window {
        title: Arc<str>,
    },
    /// A second camera of the user's.
    Camera {
        name: Arc<str>,
    },
    /// A stream another app sends already encoded, such as OBS over WHIP.
    Stream {
        name: Arc<str>,
    },
    /// No picture: only the audio goes out.
    SoundOnly,
}

/// What audio goes with the local share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedAudio {
    /// Only this application's audio.
    Application { name: Arc<str> },
    /// Everything the desktop plays.
    SystemMix,
    /// The audio the streaming app sends with its picture.
    Stream { name: Arc<str> },
    /// No audio goes with the share.
    None,
}

/// The local share while it is live: what the user is told goes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareVm {
    pub video: SharedVideo,
    pub audio: SharedAudio,
    /// "Follow active tab" is on: the share's audio moves to whichever stream of the same
    /// application is playing.
    pub follow_active_tab: bool,
    /// The stream is decoded and encoded again because the call refused its codec.
    pub transcoded: bool,
    /// The share's audio can be switched to something else with
    /// [`ShareApi::next_share_audio`].
    pub audio_can_change: bool,
    /// How much of the monitor or window goes out.
    pub cut: ShareCut,
    pub flow: ShareFlow,
}

/// Whether the local share goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShareFlow {
    #[default]
    Running,
    /// Nothing new goes out: the others keep the last picture and hear nothing of the share.
    Paused,
}

/// Where OBS is pointed to share into the call, when the user turned that on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsEndpointVm {
    /// The WHIP address to put in OBS's "Server" field.
    pub server: String,
    /// Whether the bearer token OBS presents exists yet.
    pub key: ObsKeyState,
}

/// The stream key OBS presents as its bearer token, without the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObsKeyState {
    /// Being read or made.
    Making,
    Ready,
    /// There is none; `reason` says why, in words safe to show.
    Missing {
        reason: String,
    },
}

/// What the user is shown about a share that is not live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharePromptVm {
    /// A stream share was asked for; the streaming app has not sent a picture yet.
    WaitingForStream,
    /// The last start of a share did not happen. The cause is in the core's log, never here.
    StartFailed,
}
