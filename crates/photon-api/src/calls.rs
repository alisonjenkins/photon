//! Calls (spec 016 step 11).
//!
//! A GUI holds a [`Call<Idle>`] it got from [`CallApi::idle_call`]. Joining takes it by value
//! and hands back a [`Call<Joined>`], the only state that exposes mute, camera and volume.
//! Leaving takes the joined call and hands back an idle one. A failed join hands the idle
//! call back with the cause. Only the core builds a call; the constructors are behind
//! feature `implementor`.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;
use photon_text::trn;

pub use photon_types::LinkQuality;

use crate::call_lock::CallLockVm;
use crate::frames::{FrameSink, FrameTarget, TileSight};
use crate::share::ShareMarkVm;
use crate::ringing::CallKind;
use crate::screen_control::ScreenControlVm;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::share::{ObsEndpointVm, RemoteShareVm, SharePromptVm, ShareSoundVm, ShareVm};
use crate::{Millis, Observable, RoomId, UserId, Volume};
use crate::sounds::OwnSoundVm;

/// How a call tile shows that its person is speaking. Chosen on the calls settings page.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SpeakingLook {
    /// The edge lights in the accent with a soft glow outside it.
    #[default]
    Glow,
    /// The edge lights, with no glow.
    Edge,
    /// Only the dot in the name pill lights.
    Off,
}

impl SpeakingLook {
    /// Every look, in the order the page offers them.
    pub const ALL: [Self; 3] = [Self::Glow, Self::Edge, Self::Off];

    /// The look's name on the page.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Glow => tr!("Glow"),
            Self::Edge => tr!("Edge"),
            Self::Off => tr!("Dot only"),
        }
    }

    /// Whether the tile's edge lights.
    #[must_use]
    pub const fn lights_edge(self) -> bool {
        matches!(self, Self::Glow | Self::Edge)
    }

    /// Whether the glow outside the edge shows.
    #[must_use]
    pub const fn glows(self) -> bool {
        matches!(self, Self::Glow)
    }
}

/// What the user chose on the calls settings page that a GUI draws or applies itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallPrefs {
    /// How a call tile shows that its person is speaking.
    pub speaking: SpeakingLook,
    /// Decode the camera's JPEG pictures on the GPU, where the GUI can.
    pub gpu_jpeg_decode: bool,
    /// Show this user's own camera among the call's tiles.
    pub show_own_camera: bool,
    /// Show people who send no video while another person does.
    pub show_without_video: bool,
}

impl Default for CallPrefs {
    fn default() -> Self {
        Self {
            speaking: SpeakingLook::default(),
            gpu_jpeg_decode: true,
            show_own_camera: true,
            show_without_video: true,
        }
    }
}

/// Whether nobody else's camera is received, and why.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CamerasHeld {
    /// They are received.
    #[default]
    No,
    /// The user turned low bandwidth mode on.
    LowBandwidth,
    /// This device's connection is weak. They come back by themselves once it is better.
    WeakConnection,
}

/// Why a call failed, in a form a GUI can match on. The `Display` text is for the user; the
/// cause, with whatever detail the server gave, is in the core's log and never here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallFailure {
    /// The call membership could not be sent to the room.
    MembershipNotSent,
    /// The room lets only some people join calls, and not this account.
    NotAllowed,
    /// The call service refused the media token.
    TokenRefused,
    /// The media server could not be reached.
    MediaServerUnreachable,
    /// The connection to the media server was lost and did not come back.
    ReconnectGaveUp { attempts: u32 },
    /// A call is already running; leave it first.
    Busy,
    /// This build cannot make calls.
    Unavailable,
}

impl fmt::Display for CallFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MembershipNotSent => {
                f.write_str(tr!("The room was not told you are joining. Try again."))
            }
            Self::NotAllowed => f.write_str(
                tr!("This room does not let you join calls. An admin can change that in Room info, \
                 under What each role may do."),
            ),
            Self::TokenRefused => f.write_str(tr!("The call service refused to let you in.")),
            Self::MediaServerUnreachable => {
                f.write_str(tr!("The call server could not be reached. Check your connection."))
            }
            Self::ReconnectGaveUp { attempts } => f.write_str(&trn!(
                *attempts,
                "The call lost its connection and did not come back after one try.",
                "The call lost its connection and did not come back after {n} tries."
            )),
            Self::Busy => f.write_str(tr!("You are already in a call. Leave it first.")),
            Self::Unavailable => f.write_str(tr!("Calls are not available in this build.")),
        }
    }
}

impl std::error::Error for CallFailure {}

/// Where the call stands, as the GUI draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CallStatus {
    #[default]
    Idle,
    Joining,
    Connected,
    /// The connection was lost; the core is trying again. `attempt` counts from 1.
    Reconnecting {
        attempt: u32,
    },
    Failed(CallFailure),
    Leaving,
}

/// One other person's device in the call.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent fact about one person"
)]
pub struct ParticipantRow {
    pub user: UserId,
    /// This is the user's own row.
    pub me: bool,
    pub speaking: bool,
    pub microphone_muted: bool,
    /// They hear nobody, by their client's own word; only Photon says so.
    pub deafened: bool,
    /// Their microphone is tuned for music (spec 020), so the GUI can show a Music badge.
    pub music: bool,
    /// How their connection to the call holds up; this user's own on their row.
    pub connection: LinkQuality,
}

/// The local controls, as they stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a separate light on the call bar")]
pub struct MuteVm {
    pub microphone_muted: bool,
    pub camera_on: bool,
    /// The user talks although the microphone is muted, and asked to be told of it.
    pub talking_muted: bool,
    /// Nobody is heard, and the microphone is muted with it.
    pub deafened: bool,
}

/// Who is in the call of the room open now, whether or not this device is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallPresenceVm {
    /// The open room this reading is for.
    pub room: RoomId,
    /// Distinct people in its call, this device left out; a person on two devices counts
    /// once.
    pub people: usize,
    /// What the call is about, as someone in it wrote.
    pub topic: Option<Arc<str>>,
}

/// Which of a person's tracks cannot be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedTrack {
    Camera,
    Screen,
    Microphone,
    ScreenAudio,
}

/// One person's track that arrived in a form this client cannot show, and the sentence that
/// says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedVm {
    pub user: UserId,
    pub track: UnsupportedTrack,
    /// What the GUI shows, such as "Cannot show @bob:example.org's video: …".
    pub notice: Arc<str>,
}

/// One person's track that is not received for now, because it kept crashing the decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PausedVm {
    pub user: UserId,
    pub track: UnsupportedTrack,
    /// What the GUI shows, such as "Paused: this camera kept crashing the decoder".
    pub notice: Arc<str>,
    /// Whether to offer a retry, by [`CallApi::retry_paused`].
    pub can_retry: bool,
}

/// Another homeserver's media server the call cannot join, and the sentence that says so.
/// Everyone who sends through it is neither seen nor heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingServerVm {
    /// The homeserver's name.
    pub server: Arc<str>,
    pub people: Arc<[UserId]>,
    /// What the GUI shows, such as "Cannot reach the media server of example.org, so …".
    pub notice: Arc<str>,
}

/// Whether a watch party's controls have stepped aside (row 76): while a screen is watched,
/// the call bar, the screen's name pill and the pointer hide once the mouse has rested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WatchVm {
    /// The controls are hidden. Never true out of a watch party.
    pub calm: bool,
}

/// One microphone or camera the call can switch to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallDevice {
    pub id: Arc<str>,
    pub label: Arc<str>,
}

/// What a device is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Microphone,
    Camera,
    /// What calls and sounds play through. The choice is kept, and holds outside a call too.
    Speaker,
}

/// The devices a call can use and the ones it uses now. `None` is the system default.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DevicesVm {
    /// Found by the last [`CallApi::list_devices`]; empty until then.
    pub microphones: Arc<[CallDevice]>,
    pub cameras: Arc<[CallDevice]>,
    /// The id of the microphone in use.
    pub microphone: Option<Arc<str>>,
    /// The id of the camera in use.
    pub camera: Option<Arc<str>>,
    /// The speakers to pick from; empty where the platform offers no choice.
    pub speakers: Arc<[CallDevice]>,
    /// The id of the picked speaker, which is on the list even while it is unplugged.
    pub speaker: Option<Arc<str>>,
}

/// Why the others may not hear the user well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicrophoneTrouble {
    /// It has given only silence since it opened.
    Silent,
    /// The others hear steady noise from it.
    Noisy,
}

/// What the core publishes about the call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CallVm {
    pub status: CallStatus,
    /// The room of the current or last call; `None` before any join.
    pub room: Option<RoomId>,
    pub participants: Arc<[ParticipantRow]>,
    pub mute: MuteVm,
    /// What is wrong with the sound of the microphone, while it is on.
    pub microphone_trouble: Option<MicrophoneTrouble>,
    pub devices: DevicesVm,
    /// The screen share this device sends; `None` while nothing is shared.
    pub local_share: Option<ShareVm>,
    /// The sounds that can be shared with no picture, found by the last
    /// [`crate::share::ShareApi::list_share_sounds`]; `None` where that cannot be done.
    pub share_sounds: Option<Arc<[ShareSoundVm]>>,
    /// What the user is shown about a share that is not live.
    pub share_prompt: Option<SharePromptVm>,
    /// Who is in the call of the open room; `None` while no room is open or before its
    /// first reading.
    pub presence: Option<CallPresenceVm>,
    /// The other homeservers' media servers the running call cannot join now, by server name.
    pub missing_servers: Arc<[MissingServerVm]>,
    /// The tracks of the running call that cannot be shown, oldest first, each once.
    pub unsupported: Arc<[UnsupportedVm]>,
    /// The others' tracks that are paused, each once.
    pub paused: Arc<[PausedVm]>,
    /// The user is in this call on another device as well, so this one joined deafened: two in
    /// one room would echo. `false` once this one is heard again or the other left.
    pub second_device: bool,
    /// Where OBS streams to, while sharing from OBS is turned on; `None` when it is off or
    /// this platform cannot listen for it. Set apart from the call: it holds outside one.
    pub obs_endpoint: Option<ObsEndpointVm>,
    /// This platform cannot show the others a screen, as in the browser of a phone. A GUI does not
    /// offer it. Set apart from the call: it holds outside one.
    pub cannot_share_screen: bool,
    /// The screens other people share now, sorted by user.
    pub remote_shares: Arc<[RemoteShareVm]>,
    /// Whose share is shown for a look before it is watched. Its picture arrives like that of a
    /// watched one, and belongs beside the offer to watch it and not among the tiles.
    pub share_preview: Option<UserId>,
    /// Whether low bandwidth mode is on in the running call, and why.
    pub cameras_held: CamerasHeld,
    /// The cameras that can be shared beside the user's own, of those found by the last
    /// [`CallApi::list_devices`].
    pub share_cameras: Arc<[CallDevice]>,
    /// Who watches this device's own share, sorted; empty while nothing is shared. Only
    /// people whose client says so are here: another client may watch and send no word.
    pub share_watchers: Arc<[UserId]>,
    /// Whether the call is locked, and who waits to be let in.
    pub lock: CallLockVm,
    /// Who asks this user to mute, the first to ask first. Empty while the microphone is off.
    pub mute_asks: Arc<[UserId]>,
    /// Who may use whose mouse and keyboard on a shared screen.
    pub control: ScreenControlVm,
    /// The tile this device's own camera preview is shown on, while it sends one. GUIs draw
    /// it flipped left to right, like a mirror; the people in the call see it unflipped.
    pub own_camera: Option<FrameTarget>,
    /// The tile this user's own shared screen is shown on, while there is one.
    pub own_screen: Option<FrameTarget>,
    /// What people draw on the shared screens now, the oldest first. Each fades by itself.
    pub share_marks: Arc<[ShareMarkVm]>,
    /// How loud each person of the call plays here, for those not at full volume, sorted by
    /// user. A call starts with the volumes set in earlier ones; none is somebody muted.
    pub volumes: Arc<[(UserId, Volume)]>,
    /// The user's own sounds for the soundboard, in order. Set apart from the call: they hold
    /// outside one.
    pub own_sounds: Arc<[OwnSoundVm]>,
    /// The people the user hears over the others, sorted. Holds outside a call too.
    pub heard_first: Arc<[UserId]>,
    /// Whole minutes since the first person joined the call; `None` until it is up here.
    pub minutes: Option<u64>,
    /// What the call is about, as someone in it wrote.
    pub topic: Option<Arc<str>>,
}

impl CallVm {
    /// How many people are in a call in `room`. Zero for any other room, so a reading that
    /// arrives after the user switched rooms is never shown against the wrong one.
    #[must_use]
    pub fn people_in(&self, room: &str) -> usize {
        self.presence
            .as_ref()
            .filter(|presence| presence.room.as_str() == room)
            .map_or(0, |presence| presence.people)
    }

    /// What the call in `room` is about, for someone who is not in it. `None` for any other
    /// room, as with [`Self::people_in`].
    #[must_use]
    pub fn topic_in(&self, room: &str) -> Option<&str> {
        self.presence
            .as_ref()
            .filter(|presence| presence.room.as_str() == room)
            .and_then(|presence| presence.topic.as_deref())
    }

    /// Why the tile of `user` showing `kind` cannot show its media, if it cannot: a camera
    /// or avatar tile carries the person's camera and microphone, a screen tile their screen
    /// and its audio.
    #[must_use]
    pub fn unsupported_notice(
        &self,
        user: &UserId,
        kind: crate::parts::TileKind,
    ) -> Option<Arc<str>> {
        tile_notice(&self.unsupported, user, kind)
    }
}

/// The first of `notices` that is for the tile of `user` showing `kind`, as
/// [`CallVm::unsupported_notice`] picks it.
#[must_use]
pub fn tile_notice(
    notices: &[UnsupportedVm],
    user: &UserId,
    kind: crate::parts::TileKind,
) -> Option<Arc<str>> {
    use crate::parts::TileKind;
    notices
        .iter()
        .find(|unsupported| {
            &unsupported.user == user
                && match kind {
                    TileKind::Camera | TileKind::Avatar => matches!(
                        unsupported.track,
                        UnsupportedTrack::Camera | UnsupportedTrack::Microphone
                    ),
                    TileKind::Screen => matches!(
                        unsupported.track,
                        UnsupportedTrack::Screen | UnsupportedTrack::ScreenAudio
                    ),
                }
        })
        .map(|unsupported| Arc::clone(&unsupported.notice))
}

/// Typestate: no call is running.
#[derive(Debug)]
pub struct Idle(());
/// Typestate: the join is under way.
#[derive(Debug)]
pub struct Joining(());
/// Typestate: the call is up, or reconnecting (see [`CallStatus::Reconnecting`]).
#[derive(Debug)]
pub struct Joined(RoomId);

/// The call in state `S`. Not `Clone`: it has one owner.
#[derive(Debug)]
pub struct Call<S>(S);

impl Call<Joined> {
    #[must_use]
    pub const fn room(&self) -> &RoomId {
        &self.0.0
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Call<Idle> {
    #[must_use]
    pub const fn idle() -> Self {
        Self(Idle(()))
    }

    #[must_use]
    pub const fn begin(self) -> Call<Joining> {
        Call(Joining(()))
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Call<Joining> {
    #[must_use]
    pub const fn connected(self, room: RoomId) -> Call<Joined> {
        Call(Joined(room))
    }

    #[must_use]
    pub const fn failed(self) -> Call<Idle> {
        Call::idle()
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Call<Joined> {
    #[must_use]
    pub fn left(self) -> Call<Idle> {
        Call::idle()
    }
}

/// A join that did not succeed: the idle call comes back with the cause.
#[derive(Debug)]
pub struct JoinFailed {
    pub call: Call<Idle>,
    pub failure: CallFailure,
}

/// Joining and leaving a call, and its controls.
pub trait CallApi: Sized {
    fn call(&self) -> &Observable<CallVm>;

    /// An idle call to join with. More than one may exist; the core refuses a join while
    /// another call runs with [`CallFailure::Busy`].
    fn idle_call(&self) -> Call<Idle>;

    /// Join the call in `room`. The view-model goes `Joining`, then `Connected`, or `Failed`
    /// with the idle call handed back. A voice call starts with the camera off, and one this
    /// device starts is announced as `kind`.
    fn join(
        &self,
        session: &Session<SignedIn>,
        call: Call<Idle>,
        room: RoomId,
        kind: CallKind,
    ) -> BoxFuture<Result<Call<Joined>, JoinFailed>>;

    /// Leave the call. The membership is removed and the media released before the future
    /// resolves.
    fn leave(&self, call: Call<Joined>) -> BoxFuture<Call<Idle>>;

    /// Receive `user`'s paused `track` again now, on every device it is paused for.
    fn retry_paused(&self, call: &Call<Joined>, user: &UserId, track: UnsupportedTrack);

    fn set_microphone_muted(&self, call: &Call<Joined>, muted: bool);

    /// Hear nobody and mute the microphone, or hear everybody again and put the microphone
    /// back as it was. Unmuting the microphone while deafened ends that as well.
    fn set_deafened(&self, call: &Call<Joined>, deafened: bool);

    /// Say what the call is about, for everyone in it; empty takes it away.
    fn set_call_topic(&self, call: &Call<Joined>, topic: &str);

    fn set_camera_on(&self, call: &Call<Joined>, on: bool);

    /// Look up the microphones and cameras; they arrive in [`CallVm::devices`].
    fn list_devices(&self, call: &Call<Joined>);

    /// Switch `kind` to the device with id `device`, or the system default for `None`. The
    /// choice shows in [`CallVm::devices`] once it took.
    fn choose_device(&self, call: &Call<Joined>, kind: DeviceKind, device: Option<Arc<str>>);

    /// Play `user` over the others in every call: while they speak, everyone else is quieter
    /// for this user alone. [`CallVm::heard_first`] has whom.
    fn hear_first(&self, user: &UserId, first: bool);

    /// Play `user`'s devices at `volume`.
    fn set_participant_volume(&self, call: &Call<Joined>, user: &UserId, volume: Volume);

    /// Whether the watch party's controls are calm; see [`Self::watch_activity`].
    fn watch(&self) -> &Observable<WatchVm>;

    /// Tell the core, at `now` (time since any fixed start the GUI keeps), whether a screen
    /// is watched and whether pointer or key input came since the last report. Returns how
    /// long until the controls are due to hide, so the GUI reports again then even with no
    /// input; `None` when nothing is due. Starting a watch party counts as input, so its
    /// controls show for a while first.
    fn watch_activity(&self, watching: bool, input: bool, now: Millis) -> Option<Millis>;

    /// Hand each video track's newest waiting frame to `sink`, and clear the tiles of tracks
    /// that left. A new frame wakes the UI, so a frontend calls this each time it wakes; with
    /// no call it does nothing.
    fn show_frames(&self, sink: &mut impl FrameSink);

    /// Say how every tile with a picture stands on screen, replacing what was said before, so
    /// that a camera nobody can see is not received and a small one is received small. A tile
    /// not named counts as in full view; a GUI that never calls this gets every camera whole.
    /// Sound is not affected.
    fn show_tile_sights(&self, sights: &[(FrameTarget, TileSight)]);

    /// Say where across the call each person is, replacing what was said before: -1 is the
    /// far left and 1 the far right. Someone who wants it hears each voice from there; whoever
    /// is not named is heard from the middle.
    fn place_voices(&self, places: &[(UserId, f32)]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::TileKind;

    fn present(room: &str, people: usize) -> CallVm {
        CallVm {
            presence: Some(CallPresenceVm {
                room: RoomId::new(room),
                people,
                topic: Some("Raid night".into()),
            }),
            ..CallVm::default()
        }
    }

    #[test]
    fn people_are_counted_only_for_the_room_read() {
        let vm = present("!a:x", 3);
        assert_eq!(vm.people_in("!a:x"), 3);
        assert_eq!(vm.people_in("!b:x"), 0);
        assert_eq!(vm.topic_in("!a:x"), Some("Raid night"));
        assert_eq!(vm.topic_in("!b:x"), None);
        assert_eq!(CallVm::default().people_in("!a:x"), 0);
    }

    fn unsupported(user: &str, track: UnsupportedTrack) -> UnsupportedVm {
        UnsupportedVm {
            user: UserId::new(user),
            track,
            notice: Arc::from(format!("{user} {track:?}")),
        }
    }

    #[test]
    fn a_tile_shows_the_notice_for_its_own_tracks() {
        let vm = CallVm {
            unsupported: Arc::from([
                unsupported("@bob:x", UnsupportedTrack::ScreenAudio),
                unsupported("@ann:x", UnsupportedTrack::Microphone),
                unsupported("@bob:x", UnsupportedTrack::Camera),
            ]),
            ..CallVm::default()
        };
        let bob = UserId::new("@bob:x");
        let ann = UserId::new("@ann:x");
        assert_eq!(
            vm.unsupported_notice(&bob, TileKind::Camera).as_deref(),
            Some("@bob:x Camera")
        );
        assert_eq!(
            vm.unsupported_notice(&bob, TileKind::Screen).as_deref(),
            Some("@bob:x ScreenAudio")
        );
        assert_eq!(
            vm.unsupported_notice(&ann, TileKind::Avatar).as_deref(),
            Some("@ann:x Microphone")
        );
        assert_eq!(vm.unsupported_notice(&ann, TileKind::Screen), None);
        assert_eq!(
            vm.unsupported_notice(&UserId::new("@cy:x"), TileKind::Camera),
            None
        );
    }

    #[test]
    fn each_speaking_look_lights_the_edge_and_glows_as_its_name_says() {
        let looks = [
            (SpeakingLook::Glow, true, true),
            (SpeakingLook::Edge, true, false),
            (SpeakingLook::Off, false, false),
        ];
        for (look, edge, glow) in looks {
            assert_eq!(look.lights_edge(), edge, "{look:?} edge");
            assert_eq!(look.glows(), glow, "{look:?} glow");
        }
    }

    #[test]
    fn a_call_failure_says_what_went_wrong() {
        let shown = [
            (CallFailure::MembershipNotSent, "not told you are joining"),
            (CallFailure::NotAllowed, "does not let you join calls"),
            (CallFailure::TokenRefused, "refused"),
            (CallFailure::MediaServerUnreachable, "could not be reached"),
            (
                CallFailure::ReconnectGaveUp { attempts: 4 },
                "after 4 tries",
            ),
            (CallFailure::Busy, "already in a call"),
            (CallFailure::Unavailable, "not available"),
        ];
        for (failure, cause) in shown {
            let text = failure.to_string();
            assert!(text.contains(cause), "{failure:?}: {text}");
        }
    }
}
