//! What a running call reports to a front end, beyond the contract's `CallVm`.

use photon_api::calls::CamerasHeld;
use photon_platform::call_media::MissingSfu;
use photon_platform::call_media::PausedMedia;

use super::controls::ControlsStatus;
use super::door::DoorState;
use super::members::{CallMembers, Speaking};
use super::mic_muted::MicMuted;
use super::remote::RemoteMedia;
use super::screen_control::ControlStatus;
use super::share_marks::ShownMark;
use super::state::CallState;
use super::tiles::TileTrack;
use super::unsupported::UnsupportedNotices;
use super::watch_together::WatchStatus;
use super::weak_links::WeakLinks;

/// Where the call stands. Whatever owns the [`super::session::CallSession`] writes it after
/// each request it handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStatus {
    /// The room of the current or last call; `None` before any join.
    pub room_id: Option<String>,
    pub state: CallState,
    /// Remote participants whose tracks are subscribed.
    pub participants: usize,
}

impl Default for CallStatus {
    fn default() -> Self {
        Self {
            room_id: None,
            state: CallState::Idle,
            participants: 0,
        }
    }
}

/// Everything a running call reports, published whole into the call's
/// [`crate::CallShared`] so a front end never reads a half-written state.
#[derive(Debug, Clone, Default)]
pub struct CallDetail {
    pub call: CallStatus,
    pub controls: ControlsStatus,
    /// The session's video tracks, for the tile roster. Empty when there is no session.
    pub tiles: Vec<TileTrack>,
    pub members: CallMembers,
    pub speaking: Speaking,
    /// Whose connection to the call is poor or lost.
    pub weak_links: WeakLinks,
    /// Who has their microphone off.
    pub mic_muted: MicMuted,
    /// Who is sending music (spec 020), as their membership says; this user as the Voice
    /// page says.
    pub music: Vec<String>,
    /// What the call is about, as its people say.
    pub topic: Option<String>,
    pub remote: RemoteMedia,
    /// Whether low bandwidth mode holds back the others' cameras.
    pub cameras_held: CamerasHeld,
    /// Who watches this device's own share, by their own word: user ids, sorted. Empty
    /// while nothing is shared.
    pub share_watchers: Vec<String>,
    /// What people draw on the shared screens now, the oldest first.
    pub share_marks: Vec<ShownMark>,
    /// This device joined silent, because its user is in the call on another one, and still is.
    pub second_device: bool,
    /// Who may use whose mouse and keyboard on a shared screen.
    pub control: ControlStatus,
    /// Which of the others hear nobody, on every device they are in the call with: user ids,
    /// sorted, by their own word.
    pub deafened: Vec<String>,
    /// Who asks this user to mute: user ids, the first to ask first.
    pub mute_asks: Vec<String>,
    /// Whether the call is locked, and who waits.
    pub door: DoorState,
    /// Who last said that this device has to leave, by user id. Nothing says yet that they may.
    pub told_to_leave: Option<String>,
    /// The video shown to everybody in the call.
    pub together: Option<WatchStatus>,
    /// The others' tracks this client cannot show, each once.
    pub unsupported: UnsupportedNotices,
    /// The others' tracks not received for now, because they kept crashing the decoder.
    pub paused: Vec<PausedMedia>,
    /// Who has a membership in the call but is not in it on any device, sorted: they went away
    /// without leaving, and it has not run out yet.
    pub not_there: Vec<String>,
    /// The other homeservers' media servers the call should be on and is not.
    pub missing_sfus: Vec<MissingSfu>,
    /// Whole minutes the call has run; `None` until it is up.
    pub minutes: Option<u64>,
}
