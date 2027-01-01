//! Joining and leaving a call, served through `CallApi`.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use photon_platform::BoxFuture;
use photon_platform::call_media::{CameraView, ParticipantId, TrackKind};
use photon_platform::share_audio::AudioScope;
use photon_types::MediaDevice;
use futures_channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures_channel::oneshot;
use photon_api::call_lock::CallLockVm;
use photon_api::calls::{
    CallDevice, CallFailure, CallPresenceVm, CallStatus, CallVm, DevicesVm, MicrophoneTrouble,
    MuteVm, ParticipantRow,
};
use photon_api::events::Event;
use photon_api::strings::MessageId;
use photon_api::frames::{FrameSink, FrameTarget, TileSight};
use photon_api::share::{
    ObsEndpointVm, RemoteShareVm, ShareFlow, SharePromptVm, ShareVm, SharedAudio, SharedVideo,
};
use photon_api::sounds::{BoardSound, OwnSlot, SoundId};
use photon_api::{Observable, RoomId, UserId, Volume};
use tracing::Instrument as _;

use crate::call::controls::{CallControlRequest, ControlsStatus};
use crate::call::indicator::{AudioIndicator, VideoIndicator};
use crate::call::left_alone::{LeftAlone, Round};
use crate::call::missing_servers;
use crate::call::connection::ConnectionWatch;
use crate::call::paused;
use crate::call::owner::{CallBuilder, joining};
use crate::call::presence_feed::{PresenceFeed, PresenceReading, PresenceWatcher};
use crate::call::pump::FramePump;
use crate::call::remote::RemoteMedia;
use crate::call::screen_control::ControlRequest;
use crate::call::sights::{camera_views, hidden_tiles};
use crate::call::stage::Speakers;
use crate::call::stage::sends_something;
use crate::call::state::{CallError, CallState};
use crate::call::status::CallDetail;
use crate::call::tiles::TileTrack;
use crate::call::video_quality::VideoQualityControl;
use crate::camera_effect::CameraEffectControl;
use crate::device_check::CallStart;
use crate::events::Events;
use crate::captions::CaptionsShared;
use crate::recording::RecordingShared;
use crate::breakout::BreakoutShared;
use crate::stage::StageShared;
use crate::share_clip::Clips;
use crate::request_ui_wake;
use crate::runtime::unix_now_ms;
use crate::runtime::KeyClock;
use crate::settings::sections::calls::CallsPage;
use crate::settings::sections::notifications::OwnCall;
use crate::speakers::SpeakerChoice;
use crate::sounds::board::{OwnBoard, OwnSound};
use crate::sounds::call::sound_of;
use crate::sounds::synth;
use crate::voice::VoiceControl;
use crate::watch_together::TogetherShared;
use crate::call::topic::TopicControl;

mod share_cameras;
pub mod share_sounds;

/// What a running call reports beyond [`CallVm`], and how often it changed.
#[derive(Debug, Default)]
struct DetailSlot {
    /// Bumped on every write, so a reader copies only what changed.
    revision: u64,
    detail: CallDetail,
}

/// Spawns a call task where the frontend's executor runs it: a tokio runtime natively, the
/// page's event loop in a browser, a test's own pool in a test.
pub type CallSpawn = Arc<dyn Fn(BoxFuture<'static, ()>) + Send + Sync>;

/// What runs a call task: the builder that makes it and the spawner that runs it.
struct Wiring {
    builder: Arc<dyn CallBuilder>,
    spawn: CallSpawn,
}

/// The one call task, while it runs, and who waits on it.
#[derive(Default)]
struct TaskSlot {
    /// Controls for the running task; `None` once it ended, or before the first start.
    requests: Option<UnboundedSender<CallControlRequest>>,
    /// A join waiting to hear whether the task connected or failed.
    connected: Option<oneshot::Sender<Result<(), CallFailure>>>,
    /// Leaves waiting for the task to end.
    ended: Vec<oneshot::Sender<()>>,
}

/// The one place a call's state lives.
///
/// The running call task writes [`CallDetail`] here and the [`CallVm`] is derived from it,
/// never written apart. The futures the call service hands out share it.
pub struct CallShared {
    vm: Observable<CallVm>,
    /// Set once by the frontend; until then no call can start.
    wiring: OnceLock<Wiring>,
    task: Mutex<TaskSlot>,
    /// The running call's tiles, members, controls and the rest; see [`CallDetail`].
    detail: Mutex<DetailSlot>,
    /// Where the join and leave sounds go.
    events: Arc<Events>,
    /// The settings page that offers the device picker while a call is held.
    page: Option<Arc<CallsPage>>,
    /// The last moments of the own share.
    clips: Arc<Clips>,
    /// The running call's recording, which ends with it.
    recording: Arc<RecordingShared>,
    /// The captions of the running call.
    captions: Arc<CaptionsShared>,
    /// Who is in the call of the open room.
    presence: Mutex<Presence>,
    /// Held from reading the state to publishing the view model, so publishes keep order.
    publishing: Mutex<()>,
    /// Where OBS is pointed, as the OBS page last said. Its lock is held across a publish so
    /// the call's writes and the page's cannot leave an older one on screen.
    obs: Mutex<Option<ObsEndpointVm>>,
    /// Whether this platform has no way to share a screen. Written under [`Self::publishing`].
    no_screens: AtomicBool,
    /// The speakers and the picked one, as last shown. Written under [`Self::publishing`].
    speakers: Mutex<SpeakerChoice>,
    /// The user's own sounds, as last shown. Written under [`Self::publishing`].
    own_board: Mutex<OwnBoard>,
    /// Who may speak in the running call.
    stage: StageShared,
    /// The breakout rooms of the running call.
    groups: BreakoutShared,
    /// Whom the running call was last told this user hears. A call begins with everybody.
    heard: Mutex<Speakers>,
    /// What the next call starts with.
    start: Mutex<CallStart>,
    left_alone: Arc<LeftAlone>,
    /// Takes the names of those who tell this device to leave the running call; closed once one
    /// of them turned out to have the right to.
    told: Mutex<Option<UnboundedSender<String>>>,
    /// The video shown to everybody in the call.
    together: Arc<TogetherShared>,
    /// The tracks the frontend's frame sink is fed from; see [`Self::show_frames`].
    pump: Mutex<FramePump>,
    /// What the running call was last told is needed of each camera.
    camera_views: Mutex<Vec<(ParticipantId, CameraView)>>,
    /// Whose connection the GUI shows, and how it is.
    connection: Arc<ConnectionWatch>,
    /// How the running call sends its pictures, as the Calls page says.
    video_quality: Arc<VideoQualityControl>,
    /// The voice choices every call's microphone follows.
    voice: Arc<VoiceControl>,
    /// What the running call is about.
    topic: Arc<TopicControl>,
    /// The backdrop every call's camera follows.
    camera_effects: Arc<CameraEffectControl>,
}

/// The open room's call watch, and its latest reading.
#[derive(Default)]
struct Presence {
    /// Set once by the frontend's wiring; until then no room's call is watched.
    watcher: Option<PresenceWatcher>,
    /// The room the GUI has open or is opening.
    room: Option<RoomId>,
    /// The latest reading for `room`.
    shown: Option<CallPresenceVm>,
}

impl std::fmt::Debug for CallShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallShared")
            .field("vm", &self.vm)
            .field("wired", &self.wiring.get().is_some())
            .finish_non_exhaustive()
    }
}

impl Default for CallShared {
    fn default() -> Self {
        Self::new()
    }
}

impl CallShared {
    /// A service whose sounds go nowhere, for a frontend with no core of its own.
    #[must_use]
    pub fn new() -> Self {
        Self::with_events(Arc::default(), None, Arc::default(), Arc::default())
    }

    /// A service that pushes the call's join and leave sounds to `events`, tells `page`
    /// whether a call is held, and gives each call's microphone `voice` to follow and its
    /// camera `camera_effects`.
    #[must_use]
    pub(crate) fn with_events(
        events: Arc<Events>,
        page: Option<Arc<CallsPage>>,
        voice: Arc<VoiceControl>,
        camera_effects: Arc<CameraEffectControl>,
    ) -> Self {
        Self {
            vm: Observable::new(CallVm::default(), request_ui_wake),
            wiring: OnceLock::new(),
            task: Mutex::new(TaskSlot::default()),
            detail: Mutex::new(DetailSlot::default()),
            events,
            clips: page
                .as_ref()
                .map_or_default(|page| Arc::clone(page.clips())),
            recording: Arc::new(RecordingShared::new(Arc::clone(&voice))),
            captions: Arc::new(CaptionsShared::new()),
            presence: Mutex::default(),
            publishing: Mutex::new(()),
            obs: Mutex::new(None),
            no_screens: AtomicBool::new(false),
            speakers: Mutex::default(),
            own_board: Mutex::default(),
            stage: StageShared::default(),
            groups: BreakoutShared::default(),
            heard: Mutex::default(),
            start: Mutex::default(),
            left_alone: Arc::default(),
            told: Mutex::default(),
            together: Arc::default(),
            pump: Mutex::default(),
            camera_views: Mutex::default(),
            connection: Arc::default(),
            video_quality: page
                .as_ref()
                .map_or_default(|page| Arc::clone(page.quality())),
            voice,
            topic: Arc::default(),
            camera_effects,
            page,
        }
    }

    /// The video everybody in the call may watch.
    pub(crate) const fn together(&self) -> &Arc<TogetherShared> {
        &self.together
    }

    /// Whose connection is shown: the running call reads it and answers there.
    #[must_use]
    pub const fn connection(&self) -> &Arc<ConnectionWatch> {
        &self.connection
    }

    /// The voice choices each call's microphone follows: the media pipeline is started with
    /// it, and the Voice page sets it.
    #[must_use]
    pub const fn voice(&self) -> &Arc<VoiceControl> {
        &self.voice
    }

    /// Keeps the last moments of the own share, for the user to save.
    #[must_use]
    pub const fn clips(&self) -> &Arc<Clips> {
        &self.clips
    }

    /// Save the last moments of the own share, and say whether there are any.
    pub(crate) fn save_clip(&self) -> bool {
        let kept = self.clips.vm().snapshot().keeps.is_some();
        if let Some(wiring) = self.wiring.get().filter(|_| kept) {
            let saving = Arc::clone(&self.clips).save(Arc::clone(&self.events));
            (wiring.spawn)(Box::pin(saving));
        }
        kept
    }

    /// The captions of the running call.
    pub(crate) const fn captions(&self) -> &Arc<CaptionsShared> {
        &self.captions
    }

    /// The running call's recording.
    pub(crate) const fn recording(&self) -> &Arc<RecordingShared> {
        &self.recording
    }

    /// The stage of the running call.
    pub(crate) const fn stage(&self) -> &StageShared {
        &self.stage
    }

    /// The breakout rooms of the running call.
    pub(crate) const fn groups(&self) -> &BreakoutShared {
        &self.groups
    }

    /// Tell the running call whom this user hears, by its stage and its groups.
    pub(crate) fn tell_who_is_heard(&self) {
        let within = self.groups.within(unix_now_ms());
        let speakers = self.stage.speakers().of(within);
        let before = std::mem::replace(&mut *lock(&self.heard), speakers.clone());
        if before != speakers {
            self.send(CallControlRequest::SetSpeakers(speakers));
        }
    }

    /// Tell the user `event`.
    pub(crate) fn say(&self, event: Event) {
        self.events.push(event);
    }

    /// Whether the user asked to be told when they talk while muted.
    pub(crate) fn overhears_muted(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.overhears_muted())
    }

    /// What the running call is about: this device's membership is sent with it.
    #[must_use]
    pub const fn topic(&self) -> &Arc<TopicControl> {
        &self.topic
    }

    /// The backdrop each call's camera follows: the media pipeline is started with it, and
    /// the Camera page sets it.
    #[must_use]
    pub const fn camera_effects(&self) -> &Arc<CameraEffectControl> {
        &self.camera_effects
    }

    /// How each call sends the camera and a shared screen: the media pipeline is started with
    /// it, and the Calls page sets it.
    #[must_use]
    pub fn video_quality(&self) -> Arc<VideoQualityControl> {
        Arc::clone(&self.video_quality)
    }

    /// Whether something turns down while people speak, so that a call tells at once who does.
    pub(crate) fn listens_closely(&self) -> bool {
        self.page
            .as_ref()
            .is_some_and(|page| page.lowers_others() || !page.heard_first().is_empty())
    }

    /// Whom every call plays over the others, by user id.
    pub(crate) fn heard_first(&self) -> BTreeSet<String> {
        let page = self.page.as_ref();
        page.map_or_default(|page| page.heard_first().people())
    }

    fn heard_first_vm(&self) -> Arc<[UserId]> {
        self.heard_first().iter().map(|user| UserId::new(user.as_str())).collect()
    }

    /// Whom the user hears over the others changed.
    pub(crate) fn heard_first_changed(&self) {
        self.republish();
    }

    /// Watch who is in the call of the open room through `feed`. The first feed stays.
    pub fn watch_presence(self: &Arc<Self>, feed: Arc<dyn PresenceFeed>) {
        let mut presence = lock(&self.presence);
        if presence.watcher.is_some() {
            tracing::warn!("the call presence feed was given twice; the first stays");
            return;
        }
        let shared = Arc::downgrade(self);
        presence.watcher = Some(PresenceWatcher::with_on_reading(
            feed,
            Arc::new(move |reading| {
                if let Some(shared) = shared.upgrade() {
                    shared.heard_presence(&reading);
                }
            }),
        ));
        let room = presence.room.clone();
        drop(presence);
        // A room opened before the feed came is watched now.
        if let Some(room) = room {
            self.follow_room(Some(&room));
        }
    }

    /// The GUI has `room` open, or is opening it; `None` when no room is open. Watches who
    /// is in that room's call, and drops the reading of the room before. The same room
    /// again keeps its watch.
    #[tracing::instrument(name = "calls.follow_room", skip_all, fields(open = room.is_some()))]
    pub fn follow_room(&self, room: Option<&RoomId>) {
        let spawn = self.wiring.get().map(|wiring| Arc::clone(&wiring.spawn));
        let mut presence = lock(&self.presence);
        presence.room = room.cloned();
        let run = |task: BoxFuture<'static, ()>| {
            if let Some(spawn) = &spawn {
                spawn(task);
            }
        };
        let run: &dyn Fn(BoxFuture<'static, ()>) = &run;
        let moved = presence.watcher.as_mut().is_none_or(|watcher| {
            watcher.follow(room.map(RoomId::as_str), spawn.as_ref().map(|_| run))
        });
        let cleared = moved && presence.shown.take().is_some();
        drop(presence);
        if cleared {
            self.republish();
        }
    }

    /// `room` did not open: stop watching its call, unless another room was opened since.
    pub fn forget_room(&self, room: &RoomId) {
        let still_open = lock(&self.presence).room.as_ref() == Some(room);
        if still_open {
            self.follow_room(None);
        }
    }

    /// A reading from the watch task: shown if it is still for the open room.
    fn heard_presence(&self, reading: &PresenceReading) {
        let mut presence = lock(&self.presence);
        let room = match &presence.room {
            Some(room) if room.as_str() == reading.room_id => room.clone(),
            _ => return,
        };
        let next = Some(CallPresenceVm {
            room,
            people: reading.people,
            topic: reading.topic.as_deref().map(Arc::from),
        });
        if presence.shown == next {
            return;
        }
        presence.shown = next;
        drop(presence);
        self.republish();
    }

    fn presence_vm(&self) -> Option<CallPresenceVm> {
        lock(&self.presence).shown.clone()
    }

    /// Publish the view model again from the last detail, after the presence changed.
    fn republish(&self) {
        // So a detail published meanwhile is not overwritten by this older one.
        let publishing = lock(&self.publishing);
        let obs = lock(&self.obs);
        let mut vm = vm_of(&self.detail().1);
        vm.presence = self.presence_vm();
        vm.obs_endpoint.clone_from(&obs);
        vm.cannot_share_screen = self.no_screens.load(Ordering::Relaxed);
        self.add_speakers(&mut vm);
        vm.heard_first = self.heard_first_vm();
        vm.own_sounds = lock(&self.own_board).vm();
        self.vm.publish(vm);
        drop(obs);
        drop(publishing);
    }

    /// Tell the call's view model which speakers there are and which is picked.
    pub(crate) fn show_speakers(&self, choice: SpeakerChoice) {
        let publishing = lock(&self.publishing);
        let mut speakers = lock(&self.speakers);
        if *speakers == choice {
            return;
        }
        *speakers = choice;
        drop(speakers);
        let mut vm = CallVm::clone(&self.vm.snapshot());
        self.add_speakers(&mut vm);
        self.vm.publish(vm);
        drop(publishing);
    }

    fn add_speakers(&self, vm: &mut CallVm) {
        let speakers = lock(&self.speakers);
        vm.devices.speakers = Arc::clone(&speakers.listed);
        vm.devices.speaker.clone_from(&speakers.chosen);
    }

    /// Put the user's `own` sound in its place on the soundboard, or clear the place.
    pub(crate) fn show_own_sound(&self, slot: OwnSlot, own: Option<OwnSound>) {
        let publishing = lock(&self.publishing);
        let mut board = lock(&self.own_board);
        board.put(slot, own);
        let own_sounds = board.vm();
        drop(board);
        let mut vm = CallVm::clone(&self.vm.snapshot());
        vm.own_sounds = own_sounds;
        self.vm.publish(vm);
        drop(publishing);
    }

    /// Tell the call's view model where OBS is pointed, or that sharing from OBS is off.
    pub fn show_obs(&self, endpoint: Option<ObsEndpointVm>) {
        let publishing = lock(&self.publishing);
        let mut obs = lock(&self.obs);
        if *obs == endpoint {
            return;
        }
        let mut vm = CallVm::clone(&self.vm.snapshot());
        vm.obs_endpoint.clone_from(&endpoint);
        *obs = endpoint;
        self.vm.publish(vm);
        drop(obs);
        drop(publishing);
    }

    /// Tell the call's view model that this platform has no way to share a screen.
    pub fn show_no_screens(&self) {
        let publishing = lock(&self.publishing);
        self.no_screens.store(true, Ordering::Relaxed);
        let mut vm = CallVm::clone(&self.vm.snapshot());
        vm.cannot_share_screen = true;
        self.vm.publish(vm);
        drop(publishing);
    }

    /// Give the service what runs a call. The first wiring stays; a later one is ignored,
    /// so a frontend set up twice cannot strand a running task.
    pub fn wire(&self, builder: Arc<dyn CallBuilder>, spawn: CallSpawn) {
        let captions = Arc::clone(&spawn);
        if self.wiring.set(Wiring { builder, spawn }).is_err() {
            tracing::warn!("the call service was wired twice; the first wiring stays");
            return;
        }
        self.captions.use_spawn(captions);
        // A room opened before there was anything to run its call watch on is watched now.
        let room = lock(&self.presence).room.clone();
        if let Some(room) = room {
            self.follow_room(Some(&room));
        }
    }

    /// Whether [`Self::wire`] gave the service what runs a call.
    #[must_use]
    pub fn is_wired(&self) -> bool {
        self.wiring.get().is_some()
    }

    /// Whether [`Self::watch_presence`] gave the service a feed of who is in each call.
    #[must_use]
    pub fn watches_presence(&self) -> bool {
        lock(&self.presence).watcher.is_some()
    }

    /// Replaces what the running call reports, whole, derives the view model from it and
    /// asks the UI for a frame. The one place a call's state is written, so the one place
    /// that hears who came and went and pushes the sound for it.
    pub fn publish_detail(&self, detail: CallDetail) {
        let outcome = match &detail.call.state {
            CallState::Connected => Some(Ok(())),
            CallState::Failed(error) => Some(Err(failure_from(error))),
            _ => None,
        };
        let mut vm = vm_of(&detail);
        vm.presence = self.presence_vm();
        // Held to the publish, so a presence change cannot publish an older detail after it.
        // Not the detail lock: the wake the publish sends may read the detail.
        let publishing = lock(&self.publishing);
        let obs = lock(&self.obs);
        vm.obs_endpoint.clone_from(&obs);
        vm.cannot_share_screen = self.no_screens.load(Ordering::Relaxed);
        self.add_speakers(&mut vm);
        vm.heard_first = self.heard_first_vm();
        vm.own_sounds = lock(&self.own_board).vm();
        // A panic elsewhere cannot leave the detail half-written: it is replaced whole.
        let mut slot = self.detail.lock().unwrap_or_else(PoisonError::into_inner);
        let sound = sound_of(&slot.detail, &detail);
        let members = detail.members.clone();
        let together = detail.together.clone();
        let told_to_leave = detail
            .told_to_leave
            .clone()
            .filter(|_| slot.detail.told_to_leave != detail.told_to_leave);
        slot.detail = detail;
        slot.revision = slot.revision.wrapping_add(1);
        drop(slot);
        if let Some(page) = &self.page {
            page.call(&vm);
            page.lower_others_in(&vm, members.own.as_ref().map(|own| own.user_id.as_str()));
        }
        if vm.mute.microphone_muted {
            // What is left of a sound would go out once the microphone is on again.
            self.voice.sounds().stop();
        }
        self.clips.call(&vm);
        self.captions.call(&vm);
        self.recording.call(&vm);
        self.events.set_call(own_call(&vm));
        let left_alone = self
            .left_alone
            .see(matches!(vm.status, CallStatus::Connected), &members);
        self.vm.publish(vm);
        drop(obs);
        drop(publishing);
        if let Some(sound) = sound {
            self.events.play(sound);
        }
        if let Some(round) = left_alone {
            self.end_if_left_alone(round);
        }
        self.together.see(together.as_ref());
        if let Some(user) = told_to_leave {
            self.told_by(user);
        }
        if let Some(outcome) = outcome
            && let Some(waiter) = lock(&self.task).connected.take()
        {
            let _ = waiter.send(outcome);
        }
    }

    /// The latest detail and its revision; the revision changes with every
    /// [`Self::publish_detail`].
    pub fn detail(&self) -> (u64, CallDetail) {
        let slot = self.detail.lock().unwrap_or_else(PoisonError::into_inner);
        (slot.revision, slot.detail.clone())
    }

    /// The room of the running call and who only seems to be in it, see
    /// [`CallDetail::not_there`]. `None` while there is nobody like that.
    pub fn not_there(&self) -> Option<(String, Vec<String>)> {
        let slot = lock(&self.detail);
        let detail = &slot.detail;
        let some = detail.call.state == CallState::Connected && !detail.not_there.is_empty();
        let room = detail.call.room_id.clone().filter(|_| some);
        let told = room.map(|room| (room, detail.not_there.clone()));
        drop(slot);
        told
    }

    /// The other devices in the call as (user id, device id), sorted, with the detail's
    /// revision; `None` when that is `seen`.
    pub fn other_devices_since(&self, seen: Option<u64>) -> Option<(u64, Vec<(String, String)>)> {
        let slot = lock(&self.detail);
        if seen == Some(slot.revision) {
            return None;
        }
        let others = &slot.detail.members.others;
        let mut devices: Vec<_> = others
            .iter()
            .map(|device| (device.user_id.clone(), device.device_id.clone()))
            .collect();
        let revision = slot.revision;
        drop(slot);
        devices.sort();
        Some((revision, devices))
    }

    /// Lend each video track's newest waiting frame to `sink`, and clear the tiles of tracks
    /// that left. A new frame asks the UI for a frame, so a frontend calls this each time it
    /// wakes; with no call it does next to nothing.
    pub fn show_frames(&self, sink: &mut impl FrameSink) {
        let mut pump = lock(&self.pump);
        let moved = {
            let slot = lock(&self.detail);
            (pump.revision() != Some(slot.revision))
                .then(|| (slot.revision, slot.detail.tiles.clone()))
        };
        if let Some((revision, tracks)) = moved {
            pump.follow(revision, tracks, sink);
        }
        pump.show(sink);
    }

    /// How the frontend's tiles stand on screen: the running call receives of each remote
    /// camera only what its tile needs, and a preview nobody sees rests.
    pub fn show_tile_sights(&self, sights: &[(FrameTarget, TileSight)]) {
        let mut pump = lock(&self.pump);
        pump.set_hidden(hidden_tiles(sights));
        let views = camera_views(sights.iter().filter(|(target, _)| !pump.is_own(target)));
        drop(pump);
        let mut shown = lock(&self.camera_views);
        if *shown == views {
            return;
        }
        shown.clone_from(&views);
        drop(shown);
        self.send(CallControlRequest::SetCameraViews(views));
    }

    pub const fn vm(&self) -> &Observable<CallVm> {
        &self.vm
    }

    /// Whether a join may go ahead: no task runs, or the one that runs failed and waits only
    /// to be left.
    #[must_use]
    pub fn can_start(&self) -> bool {
        lock(&self.task).requests.is_none() || self.has_failed()
    }

    fn has_failed(&self) -> bool {
        matches!(
            self.detail
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .detail
                .call
                .state,
            CallState::Failed(_)
        )
    }

    /// The next call starts with `start`: the devices, and which of them are on.
    pub(crate) fn start_with(&self, start: CallStart) {
        *lock(&self.start) = start;
    }

    /// Whether the next call is in a direct chat, which may end when the other person leaves.
    pub fn starts_in(&self, direct: bool) {
        self.left_alone.starts(direct);
    }

    /// Time the wait for someone who left a direct call by `clock` from now on.
    pub(crate) fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        self.left_alone.use_clock(clock);
    }

    /// Leave the call if nobody comes back to it in time, and the user wants that.
    fn end_if_left_alone(&self, round: Round) {
        let Some(page) = self.page.clone() else {
            return;
        };
        let Some(requests) = lock(&self.task).requests.clone() else {
            return;
        };
        let stays = Arc::clone(&self.left_alone).stays(round);
        self.spawn(Box::pin(async move {
            if stays.await && page.ends_direct_calls() {
                tracing::info!("leaving the direct call: the other person left it");
                let _ = requests.unbounded_send(CallControlRequest::Leave);
            }
        }));
    }

    /// Who tells this device to leave the call that starts now, for the account to judge.
    pub(crate) fn who_tells_to_leave(&self) -> UnboundedReceiver<String> {
        let (told, names) = mpsc::unbounded();
        *lock(&self.told) = Some(told);
        names
    }

    fn told_by(&self, user: String) {
        if let Some(told) = &*lock(&self.told) {
            let _ = told.unbounded_send(user);
        }
    }

    /// One who may do so took this device out of its call: leave, and say why. The judge lets go
    /// of the names as it answers, so an answer for a call that is over ends no later one.
    pub(crate) fn taken_out(&self) {
        let of_this_call = lock(&self.told)
            .as_ref()
            .is_some_and(UnboundedSender::is_closed);
        let runs = lock(&self.task).requests.is_some();
        if of_this_call && runs {
            tracing::info!("leaving the call: a moderator took this device out");
            self.send(CallControlRequest::Leave);
            self.events.push(Event::Toast(MessageId::TakenOutOfCall));
        }
    }

    /// What a call that starts now starts with.
    #[must_use]
    pub fn call_start(&self) -> CallStart {
        lock(&self.start).clone()
    }

    /// Start the call task for `room`.
    ///
    /// # Errors
    /// [`CallFailure::Busy`] while a task runs; [`CallFailure::Unavailable`] when nothing was
    /// wired to run one. Neither touches the view model.
    pub fn start(self: &Arc<Self>, room: &str) -> Result<(), CallFailure> {
        self.start_task(room, None)
    }

    fn start_task(
        self: &Arc<Self>,
        room: &str,
        connected: Option<oneshot::Sender<Result<(), CallFailure>>>,
    ) -> Result<(), CallFailure> {
        let Some(wiring) = self.wiring.get() else {
            tracing::warn!(room, "join refused: nothing runs a call here");
            return Err(CallFailure::Unavailable);
        };
        let (requests, receiver) = mpsc::unbounded();
        let mut task = lock(&self.task);
        if task.requests.is_some() {
            drop(task);
            tracing::warn!(room, "join refused: a call is already running");
            return Err(CallFailure::Busy);
        }
        task.requests = Some(requests);
        task.connected = connected;
        drop(task);
        // The new call starts with every camera in full.
        lock(&self.camera_views).clear();
        tracing::info!(room, "call task starting");
        self.publish_detail(joining(room));
        let run = wiring
            .builder
            .run(room.to_owned(), receiver, Arc::clone(self));
        let shared = Arc::clone(self);
        (wiring.spawn)(Box::pin(
            async move {
                run.await;
                shared.task_ended();
            }
            .instrument(tracing::info_span!("call.task")),
        ));
        Ok(())
    }

    /// Run `task` beside the call, where the frontend runs call tasks.
    pub(crate) fn spawn(&self, task: BoxFuture<'static, ()>) {
        if let Some(wiring) = self.wiring.get() {
            (wiring.spawn)(task);
        }
    }

    /// Free the slot once the task returned; what waited on it hears it ended.
    fn task_ended(&self) {
        let mut task = lock(&self.task);
        task.requests = None;
        let connected = task.connected.take();
        let ended = std::mem::take(&mut task.ended);
        drop(task);
        self.stage.over();
        self.groups.over();
        *lock(&self.heard) = Speakers::default();
        // A task that ends has left its call, whatever it last reported.
        if !matches!(self.detail().1.call.state, CallState::Idle) {
            self.publish_detail(CallDetail::default());
        }
        tracing::info!("call task ended");
        if let Some(connected) = connected {
            let _ = connected.send(Err(CallFailure::Unavailable));
        }
        for waiter in ended {
            let _ = waiter.send(());
        }
    }

    /// Send `request` to the running call task; with none running it is dropped, and so is one
    /// to send something while the stage leaves this user to listen.
    pub fn send(&self, request: CallControlRequest) {
        if sends_something(&request) && self.stage.vm().snapshot().listening {
            tracing::debug!("only the speakers on the stage send something");
            self.events.push(Event::Toast(MessageId::OnlySpeakersOnStage));
            return;
        }
        let task = lock(&self.task);
        let sent = task
            .requests
            .as_ref()
            .is_some_and(|requests| requests.unbounded_send(request).is_ok());
        drop(task);
        if !sent {
            tracing::debug!("call control dropped: no call task runs");
        }
    }

    /// Nobody controls the screen shared here any more.
    pub fn take_back_control(&self) {
        self.send(CallControlRequest::ControlScreen(ControlRequest::TakeBack));
    }

    /// Send `sound` out with the microphone, and play it here.
    pub fn play_to_call(&self, sound: BoardSound) {
        let call = self.vm.snapshot();
        let sending = matches!(
            call.status,
            CallStatus::Connected | CallStatus::Reconnecting { .. }
        ) && !call.mute.microphone_muted;
        if !sending {
            tracing::debug!("sound not played: no microphone is on in a call");
            return;
        }
        let clip = match sound {
            BoardSound::Own(slot) => lock(&self.own_board).clip(slot),
            _ => Some(synth::clip(SoundId::Board(sound))),
        };
        let Some(clip) = clip else {
            tracing::debug!(?sound, "sound not played: no file is chosen");
            return;
        };
        if self.voice.sounds().play(&clip, self.events.board_gain()) {
            self.events.play_own(SoundId::Board(sound));
        }
    }

    /// Ask the running task to leave; resolves once it ended, at once when none runs.
    pub fn leave(&self) -> impl Future<Output = ()> + use<> {
        let mut task = lock(&self.task);
        let ended = task.requests.clone().map(|requests| {
            let (waiter, ended) = oneshot::channel();
            task.ended.push(waiter);
            let _ = requests.unbounded_send(CallControlRequest::Leave);
            ended
        });
        drop(task);
        async move {
            if let Some(ended) = ended {
                let _ = ended.await;
            }
        }
    }

    /// Start a call in `room` and wait until it connects or fails. A task that failed and
    /// waits to be left is left first.
    ///
    /// # Errors
    /// The [`CallFailure`] that stopped the call, or why it could not start.
    pub async fn join(self: Arc<Self>, room: String) -> Result<(), CallFailure> {
        if self.has_failed() {
            self.leave().await;
        }
        let (waiter, connected) = oneshot::channel();
        self.start_task(&room, Some(waiter))?;
        connected.await.unwrap_or(Err(CallFailure::Unavailable))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

const fn microphone_trouble_of(controls: &ControlsStatus) -> Option<MicrophoneTrouble> {
    if controls.microphone_silent {
        Some(MicrophoneTrouble::Silent)
    } else if controls.microphone_noisy {
        Some(MicrophoneTrouble::Noisy)
    } else {
        None
    }
}

/// What frontends see of a call, read off what its task last reported. The only way a
/// [`CallVm`] is made, so the view model cannot disagree with the call task.
#[must_use]
pub fn vm_of(detail: &CallDetail) -> CallVm {
    CallVm {
        status: status_of(&detail.call.state),
        room: detail.call.room_id.as_deref().map(RoomId::new),
        participants: participants_of(detail),
        // Muted means not capturing: with no call nothing is live, so the microphone shows
        // muted and the camera off.
        mute: MuteVm {
            microphone_muted: !detail.controls.microphone_live,
            camera_on: detail.controls.camera_live,
            talking_muted: detail.controls.talking_muted,
            deafened: detail.controls.deafened,
        },
        microphone_trouble: microphone_trouble_of(&detail.controls),
        microphone_failure: detail
            .controls
            .microphone_failure
            .as_ref()
            .map(|failure| failure.message),
        camera_failure: detail
            .controls
            .camera_failure
            .as_ref()
            .map(|failure| failure.message),
        devices: devices_of(&detail.controls),
        local_share: share_of(&detail.controls),
        share_cameras: share_cameras::shown(&detail.controls),
        share_sounds: share_sounds::shown(&detail.controls),
        share_prompt: share_prompt_of(&detail.controls),
        // The open room's call is not the running call's; the service adds it.
        presence: None,
        lock: CallLockVm {
            locked: detail.door.locked,
            held_out: detail.door.held_out,
            waiting: detail
                .door
                .waiting
                .iter()
                .map(|user| UserId::new(user.as_str()))
                .collect(),
            refused: detail.door.refused,
        },
        mute_asks: detail
            .mute_asks
            .iter()
            .map(|user| UserId::new(user.as_str()))
            .collect(),
        missing_servers: missing_servers::vms(&detail.missing_sfus),
        unsupported: detail.unsupported.vms().into(),
        paused: paused::vms(&detail.paused).into(),
        second_device: detail.second_device,
        obs_endpoint: None,
        cannot_share_screen: false,
        remote_shares: remote_shares_of(&detail.remote),
        share_preview: detail.remote.previewing.as_deref().map(UserId::new),
        share_watchers: detail
            .share_watchers
            .iter()
            .map(|user| UserId::new(user.as_str()))
            .collect(),
        cameras_held: detail.cameras_held,
        share_marks: crate::call::share_marks::vms(detail),
        control: crate::call::screen_control::vm(&detail.control),
        own_camera: own_tile_of(&detail.tiles, TrackKind::Camera),
        own_screen: own_tile_of(&detail.tiles, TrackKind::Screen),
        volumes: volumes_of(&detail.remote),
        // Chosen for the whole app; the service adds them.
        own_sounds: Arc::default(),
        heard_first: Arc::default(),
        minutes: detail.minutes,
        topic: detail.topic.as_deref().map(Arc::from),
    }
}

/// The tile of this device's own camera preview or shared screen, if it sends one.
fn own_tile_of(tiles: &[TileTrack], kind: TrackKind) -> Option<FrameTarget> {
    tiles
        .iter()
        .find(|tile| tile.participant.is_none() && tile.kind == kind)
        .map(|tile| tile.target.clone())
}

/// The screens other people share, each with whether this user watches it.
fn remote_shares_of(remote: &RemoteMedia) -> Arc<[RemoteShareVm]> {
    remote
        .sharing
        .iter()
        .map(|user| RemoteShareVm {
            user: UserId::new(user.as_str()),
            watching: remote.is_watching(user),
            sound_only: remote.sound_only.contains(user),
        })
        .collect()
}

/// Who plays at less or more than full volume. A GUI's volumes stop at full.
fn volumes_of(remote: &RemoteMedia) -> Arc<[(UserId, Volume)]> {
    remote
        .volumes
        .iter()
        .map(|(user, percent)| {
            let percent = u8::try_from(*percent).unwrap_or(Volume::MAX);
            (UserId::new(user.as_str()), Volume::new(percent))
        })
        .collect()
}

/// The devices the controls found and the ones in use.
fn devices_of(controls: &ControlsStatus) -> DevicesVm {
    let listed = |devices: &[MediaDevice]| -> Arc<[CallDevice]> {
        devices
            .iter()
            .map(|device| CallDevice {
                id: device.id.as_str().into(),
                label: device.label.as_str().into(),
            })
            .collect()
    };
    DevicesVm {
        microphones: listed(&controls.microphones),
        cameras: listed(&controls.cameras),
        microphone: controls.microphone_device.as_deref().map(Into::into),
        camera: controls.camera_device.as_deref().map(Into::into),
        // Chosen for the whole app, not by the call's controls; the service adds them.
        speakers: Arc::default(),
        speaker: None,
    }
}

/// What this device does in the call `vm` shows.
const fn own_call(vm: &CallVm) -> OwnCall {
    // Not a full match on the status: only the front ends must answer for each one.
    let joined = matches!(
        vm.status,
        CallStatus::Connected | CallStatus::Reconnecting { .. }
    );
    match (joined, vm.local_share.is_some()) {
        (true, true) => OwnCall::Sharing,
        (true, false) => OwnCall::Joined,
        (false, _) => OwnCall::None,
    }
}

/// The live share, as the user is told. An indicator outlives its share by a moment while
/// the controls tear it down, so only a live share is shown.
fn share_of(controls: &ControlsStatus) -> Option<ShareVm> {
    let indicator = controls
        .screen_indicator
        .as_ref()
        .filter(|_| controls.screen_live)?;
    Some(ShareVm {
        video: match &indicator.video {
            VideoIndicator::Monitor { name } => SharedVideo::Monitor {
                name: name.as_str().into(),
            },
            VideoIndicator::Window { title } => SharedVideo::Window {
                title: title.as_str().into(),
            },
            VideoIndicator::Camera { name } => SharedVideo::Camera {
                name: name.as_str().into(),
            },
            VideoIndicator::Stream { name } => SharedVideo::Stream {
                name: name.as_str().into(),
            },
            VideoIndicator::SoundOnly => SharedVideo::SoundOnly,
        },
        audio: match &indicator.audio {
            AudioIndicator::Application { name, .. } => SharedAudio::Application {
                name: name.as_str().into(),
            },
            AudioIndicator::SystemMix => SharedAudio::SystemMix,
            AudioIndicator::Stream { name } => SharedAudio::Stream {
                name: name.as_str().into(),
            },
            AudioIndicator::None => SharedAudio::None,
        },
        follow_active_tab: controls.follow_active_tab,
        transcoded: controls.stream_transcoded,
        audio_can_change: controls.screen_audio_choices.len() > 1,
        cut: controls.screen_cut,
        flow: if controls.screen_paused {
            ShareFlow::Paused
        } else {
            ShareFlow::Running
        },
    })
}

/// The entry of `screen_audio_choices` after the one the share carries, wrapping. "No audio"
/// when there is nothing to choose.
#[must_use]
pub fn next_share_audio(controls: &ControlsStatus) -> AudioScope {
    let choices = &controls.screen_audio_choices;
    let current = controls
        .screen_indicator
        .as_ref()
        .and_then(|indicator| indicator.audio.scope())
        .unwrap_or(AudioScope::NoAudio);
    let after = choices
        .iter()
        .position(|choice| *choice == current)
        .and_then(|at| choices.get(at.checked_add(1)?));
    after
        .or_else(|| choices.first())
        .cloned()
        .unwrap_or(AudioScope::NoAudio)
}

/// A failed start outranks the wait: the wait is over once the start failed. The error's
/// text stays in the controls and the log; the GUI is told only that it failed.
const fn share_prompt_of(controls: &ControlsStatus) -> Option<SharePromptVm> {
    if controls.screen_error.is_some() {
        Some(SharePromptVm::StartFailed)
    } else if controls.stream_waiting {
        Some(SharePromptVm::WaitingForStream)
    } else {
        None
    }
}

const fn status_of(state: &CallState) -> CallStatus {
    match state {
        CallState::Idle => CallStatus::Idle,
        CallState::Joining(_) => CallStatus::Joining,
        CallState::Connected => CallStatus::Connected,
        CallState::Reconnecting { attempt, .. } => CallStatus::Reconnecting { attempt: *attempt },
        CallState::Failed(error) => CallStatus::Failed(failure_from(error)),
        CallState::Leaving(_) => CallStatus::Leaving,
    }
}

const fn failure_from(error: &CallError) -> CallFailure {
    match error {
        CallError::MembershipNotSent { .. } => CallFailure::MembershipNotSent,
        CallError::NotAllowed => CallFailure::NotAllowed,
        CallError::JwtRefused { .. } => CallFailure::TokenRefused,
        CallError::SfuUnreachable { .. } => CallFailure::MediaServerUnreachable,
        CallError::ReconnectGaveUp { attempts } => CallFailure::ReconnectGaveUp {
            attempts: *attempts,
        },
    }
}

/// One row per person, this user first, then the others in the order they joined. A person
/// with two devices gets one row, speaking when either device speaks.
fn participants_of(detail: &CallDetail) -> Arc<[ParticipantRow]> {
    let mut rows: Vec<ParticipantRow> = Vec::new();
    let devices = detail.members.own.iter().chain(&detail.members.others);
    for device in devices {
        if rows.iter().any(|row| row.user.as_str() == device.user_id) {
            continue;
        }
        rows.push(ParticipantRow {
            user: UserId::new(device.user_id.as_str()),
            me: detail.members.own.as_ref().is_some_and(|own| own.user_id == device.user_id),
            speaking: detail.speaking.user_is_speaking(&device.user_id),
            microphone_muted: detail.mic_muted.user_is_muted(&device.user_id),
            deafened: if detail.members.own.as_ref() == Some(device) {
                detail.controls.deafened
            } else {
                detail.deafened.contains(&device.user_id)
            },
            music: detail.music.contains(&device.user_id),
            connection: detail.weak_links.of_user(&device.user_id),
        });
    }
    rows.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_api::share_cut::ShareCut;
    use crate::call::controls::DeviceFailure;
    use crate::call::indicator::ShareIndicator;
    use crate::call::members::{CallMembers, Speaking};
    use crate::call::mic_muted::MicMuted;
    use crate::call::state::{JoiningProgress, LeavingProgress, ReconnectPhase};
    use crate::call::status::CallStatus as CallStatusDetail;
    use crate::call::weak_links::WeakLinks;
    use photon_api::calls::LinkQuality;
    use photon_platform::call_media::ParticipantId;
    use photon_platform::{AudioScope, ShareSource};

    fn detail_in(room: &str) -> CallDetail {
        CallDetail {
            call: CallStatusDetail {
                room_id: Some(room.to_owned()),
                state: CallState::Connected,
                participants: 2,
            },
            ..CallDetail::default()
        }
    }

    fn tile(participant: Option<ParticipantId>, kind: TrackKind, target: FrameTarget) -> TileTrack {
        TileTrack {
            track_id: photon_platform::call_media::TrackId(format!("{kind:?}")),
            kind,
            participant,
            target,
            slot: photon_platform::FrameSlot::default(),
        }
    }

    #[test]
    fn the_own_camera_and_screen_are_the_local_tiles_only() {
        use photon_api::frames::VideoTrack;
        let own = crate::call::frames::target(&device("@me:x", "PC"), VideoTrack::Camera);
        let own_screen = crate::call::frames::target(&device("@me:x", "PC"), VideoTrack::Screen);
        let theirs = crate::call::frames::target(&device("@you:x", "PHONE"), VideoTrack::Camera);
        let mut detail = detail_in("!r:x");
        detail.tiles = vec![
            tile(Some(device("@you:x", "PHONE")), TrackKind::Camera, theirs),
            tile(None, TrackKind::Screen, own_screen.clone()),
            tile(None, TrackKind::Camera, own.clone()),
        ];
        assert_eq!(vm_of(&detail).own_camera, Some(own));
        assert_eq!(vm_of(&detail).own_screen, Some(own_screen));
        detail
            .tiles
            .retain(|tile| tile.kind == TrackKind::Screen || tile.participant.is_some());
        assert_eq!(vm_of(&detail).own_camera, None);
    }

    fn device(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn in_state(state: CallState) -> CallDetail {
        CallDetail {
            call: CallStatusDetail {
                room_id: Some("!room:example.org".to_owned()),
                state,
                participants: 0,
            },
            ..CallDetail::default()
        }
    }

    #[test]
    fn each_call_state_shows_as_its_status() {
        let cases = [
            (CallState::Idle, CallStatus::Idle),
            (
                CallState::Joining(JoiningProgress::default()),
                CallStatus::Joining,
            ),
            (CallState::Connected, CallStatus::Connected),
            (
                CallState::Reconnecting {
                    attempt: 2,
                    phase: ReconnectPhase::InFlight,
                },
                CallStatus::Reconnecting { attempt: 2 },
            ),
            (
                CallState::Leaving(LeavingProgress::default()),
                CallStatus::Leaving,
            ),
        ];
        for (state, status) in cases {
            assert_eq!(vm_of(&in_state(state)).status, status);
        }
    }

    #[test]
    fn each_call_error_shows_as_its_failure() {
        let reason = || "refused".to_owned();
        let cases = [
            (
                CallError::MembershipNotSent { reason: reason() },
                CallFailure::MembershipNotSent,
            ),
            (CallError::NotAllowed, CallFailure::NotAllowed),
            (
                CallError::JwtRefused { reason: reason() },
                CallFailure::TokenRefused,
            ),
            (
                CallError::SfuUnreachable { reason: reason() },
                CallFailure::MediaServerUnreachable,
            ),
            (
                CallError::ReconnectGaveUp { attempts: 5 },
                CallFailure::ReconnectGaveUp { attempts: 5 },
            ),
        ];
        for (error, failure) in cases {
            assert_eq!(
                vm_of(&in_state(CallState::Failed(error))).status,
                CallStatus::Failed(failure)
            );
        }
    }

    #[test]
    fn the_room_comes_from_the_detail() {
        assert_eq!(vm_of(&CallDetail::default()).room, None);
        assert_eq!(
            vm_of(&in_state(CallState::Connected)).room,
            Some(RoomId::new("!room:example.org"))
        );
    }

    #[test]
    fn the_mute_controls_come_from_what_is_live() {
        let mut detail = in_state(CallState::Connected);
        detail.controls.microphone_live = true;
        detail.controls.camera_live = true;
        assert_eq!(
            vm_of(&detail).mute,
            MuteVm {
                microphone_muted: false,
                camera_on: true,
                talking_muted: false,
                deafened: false
            }
        );
        // No call: nothing is captured, so the microphone shows muted and the camera off.
        assert_eq!(
            vm_of(&CallDetail::default()).mute,
            MuteVm {
                microphone_muted: true,
                camera_on: false,
                talking_muted: false,
                deafened: false
            }
        );
    }

    #[test]
    fn a_device_that_did_not_start_is_told_by_its_message() {
        let mut detail = in_state(CallState::Connected);
        detail.controls.microphone_failure = Some(DeviceFailure {
            message: MessageId::MicrophoneNotAllowed,
            number: 1,
        });
        detail.controls.camera_failure = Some(DeviceFailure {
            message: MessageId::CameraNotFound,
            number: 2,
        });
        let vm = vm_of(&detail);
        assert_eq!(vm.microphone_failure, Some(MessageId::MicrophoneNotAllowed));
        assert_eq!(vm.camera_failure, Some(MessageId::CameraNotFound));
        let none = vm_of(&CallDetail::default());
        assert_eq!((none.microphone_failure, none.camera_failure), (None, None));
    }

    #[test]
    fn one_row_per_person_with_who_speaks_and_who_is_muted() {
        let mut detail = in_state(CallState::Connected);
        detail.members = CallMembers {
            own: Some(device("@me:example.org", "A")),
            others: vec![
                device("@bob:example.org", "B1"),
                device("@amy:example.org", "C"),
                device("@bob:example.org", "B2"),
            ],
        };
        detail.speaking = Speaking::new(vec![device("@bob:example.org", "B2")]);
        detail.mic_muted = MicMuted::new(vec!["@amy:example.org".to_owned()]);
        let row = |user: &str, speaking, microphone_muted| ParticipantRow {
            me: user == "@me:example.org",
            user: UserId::new(user),
            speaking,
            microphone_muted,
            deafened: false,
            music: false,
            connection: LinkQuality::Fine,
        };
        assert_eq!(
            *vm_of(&detail).participants,
            [
                row("@me:example.org", false, false),
                row("@bob:example.org", true, false),
                row("@amy:example.org", false, true),
            ]
        );
    }

    #[test]
    fn a_person_sending_music_is_marked_on_their_row() {
        let mut detail = detail_in("!room:example.org");
        detail.members = CallMembers {
            own: Some(device("@me:example.org", "A")),
            others: vec![device("@bob:example.org", "B")],
        };
        detail.music = vec!["@bob:example.org".to_owned()];
        let music: Vec<bool> = vm_of(&detail).participants.iter().map(|row| row.music).collect();
        assert_eq!(music, [false, true]);
    }

    #[test]
    fn a_weak_connection_is_marked_on_the_persons_row() {
        let mut detail = detail_in("!room:example.org");
        let bob = device("@bob:example.org", "B");
        detail.members = CallMembers {
            own: Some(device("@me:example.org", "A")),
            others: vec![bob.clone()],
        };
        detail.weak_links = WeakLinks::new(vec![(bob, LinkQuality::Lost)]);
        let connections: Vec<LinkQuality> = vm_of(&detail)
            .participants
            .iter()
            .map(|row| row.connection)
            .collect();
        assert_eq!(connections, [LinkQuality::Fine, LinkQuality::Lost]);
    }

    #[test]
    fn a_published_detail_is_read_back_whole_with_a_new_revision() {
        let shared = CallShared::new();
        let (before, idle) = shared.detail();
        assert_eq!(idle.call.room_id, None);

        shared.publish_detail(detail_in("!room:example.org"));

        let (after, detail) = shared.detail();
        assert_ne!(before, after, "a write must change the revision");
        assert_eq!(detail.call.room_id.as_deref(), Some("!room:example.org"));
        assert_eq!(detail.call.participants, 2);
    }

    #[test]
    fn each_publish_replaces_the_last_detail_and_bumps_the_revision() {
        let shared = CallShared::new();
        shared.publish_detail(detail_in("!one:example.org"));
        let (first, _) = shared.detail();

        shared.publish_detail(detail_in("!two:example.org"));
        let (second, detail) = shared.detail();

        assert_ne!(first, second);
        assert_eq!(detail.call.room_id.as_deref(), Some("!two:example.org"));
    }

    fn sharing(indicator: ShareIndicator) -> CallDetail {
        let mut detail = detail_in("!room:example.org");
        detail.controls.screen_live = true;
        detail.controls.screen_indicator = Some(indicator);
        detail
    }

    #[test]
    fn nothing_is_shared_or_prompted_with_no_share() {
        let vm = vm_of(&detail_in("!room:example.org"));
        assert_eq!(vm.local_share, None);
        assert_eq!(vm.share_prompt, None);
    }

    #[test]
    fn a_live_share_names_its_picture_and_audio() {
        let indicator = ShareIndicator::for_share(
            ShareSource::Monitor {
                id: "1".to_owned(),
                name: "DP-1".to_owned(),
            },
            AudioScope::Application {
                name: "Player".to_owned(),
                stream: Some("42".to_owned()),
            },
        );
        let mut detail = sharing(indicator);
        detail.controls.follow_active_tab = true;

        let share = vm_of(&detail).local_share;

        assert_eq!(
            share,
            Some(ShareVm {
                video: SharedVideo::Monitor {
                    name: "DP-1".into()
                },
                audio: SharedAudio::Application {
                    name: "Player".into()
                },
                follow_active_tab: true,
                transcoded: false,
                audio_can_change: false,
                cut: ShareCut::default(),
                flow: ShareFlow::Running,
            })
        );
    }

    #[test]
    fn a_stream_share_says_whether_it_is_transcoded() {
        let mut detail = sharing(ShareIndicator::for_stream("OBS"));
        detail.controls.stream_transcoded = true;

        let share = vm_of(&detail).local_share;

        assert_eq!(
            share,
            Some(ShareVm {
                video: SharedVideo::Stream { name: "OBS".into() },
                audio: SharedAudio::Stream { name: "OBS".into() },
                follow_active_tab: false,
                transcoded: true,
                audio_can_change: false,
                cut: ShareCut::default(),
                flow: ShareFlow::Running,
            })
        );
    }

    fn player() -> AudioScope {
        AudioScope::Application {
            name: "Player".to_owned(),
            stream: Some("42".to_owned()),
        }
    }

    fn monitor() -> ShareSource {
        ShareSource::Monitor {
            id: "1".to_owned(),
            name: "DP-1".to_owned(),
        }
    }

    fn sharing_with_choices(carried: AudioScope) -> CallDetail {
        let mut detail = sharing(ShareIndicator::for_share(monitor(), carried));
        detail.controls.screen_audio_choices =
            vec![AudioScope::NoAudio, player(), AudioScope::SystemMix];
        detail
    }

    #[test]
    fn a_share_with_audio_to_choose_from_says_its_audio_can_change() {
        let detail = sharing_with_choices(AudioScope::NoAudio);
        assert!(matches!(vm_of(&detail).local_share, Some(share) if share.audio_can_change));
    }

    #[test]
    fn a_share_with_only_no_audio_cannot_change_its_audio() {
        let mut detail = sharing_with_choices(AudioScope::NoAudio);
        detail.controls.screen_audio_choices = vec![AudioScope::NoAudio];
        assert!(matches!(vm_of(&detail).local_share, Some(share) if !share.audio_can_change));
    }

    #[test]
    fn the_next_share_audio_is_the_choice_after_the_one_carried() {
        let detail = sharing_with_choices(player());
        assert_eq!(next_share_audio(&detail.controls), AudioScope::SystemMix);
    }

    #[test]
    fn the_next_share_audio_after_the_last_choice_wraps_to_the_first() {
        let detail = sharing_with_choices(AudioScope::SystemMix);
        assert_eq!(next_share_audio(&detail.controls), AudioScope::NoAudio);
    }

    #[test]
    fn the_next_share_audio_after_none_is_the_first_with_sound() {
        let detail = sharing_with_choices(AudioScope::NoAudio);
        assert_eq!(next_share_audio(&detail.controls), player());
    }

    #[test]
    fn a_stream_share_counts_as_carrying_no_audio() {
        let mut detail = sharing(ShareIndicator::for_stream("OBS"));
        detail.controls.screen_audio_choices = vec![AudioScope::NoAudio, player()];
        assert_eq!(next_share_audio(&detail.controls), player());
    }

    #[test]
    fn with_no_choices_the_next_share_audio_is_none() {
        let detail = detail_in("!room:example.org");
        assert_eq!(next_share_audio(&detail.controls), AudioScope::NoAudio);
    }

    #[test]
    fn an_indicator_left_over_after_the_share_ended_is_not_shown() {
        let mut detail = sharing(ShareIndicator::for_stream("OBS"));
        detail.controls.screen_live = false;
        assert_eq!(vm_of(&detail).local_share, None);
    }

    #[test]
    fn a_stream_share_with_no_picture_yet_prompts_the_wait() {
        let mut detail = detail_in("!room:example.org");
        detail.controls.stream_waiting = true;

        let vm = vm_of(&detail);

        assert_eq!(vm.local_share, None);
        assert_eq!(vm.share_prompt, Some(SharePromptVm::WaitingForStream));
    }

    #[test]
    fn a_failed_start_prompts_without_its_cause() {
        let mut detail = detail_in("!room:example.org");
        detail.controls.stream_waiting = true;
        detail.controls.screen_error = Some("portal refused: /run/user/1000".to_owned());

        let vm = vm_of(&detail);

        assert_eq!(vm.share_prompt, Some(SharePromptVm::StartFailed));
        assert!(!format!("{vm:?}").contains("portal"));
    }

    #[test]
    fn a_reading_for_a_room_no_longer_open_is_not_shown() {
        let shared = CallShared::new();
        shared.follow_room(Some(&RoomId::new("!open:example.test")));

        shared.heard_presence(&PresenceReading {
            room_id: "!left:example.test".to_owned(),
            people: 3,
            topic: None,
        });
        assert_eq!(shared.vm().snapshot().presence, None, "a late reading of the room before");

        shared.heard_presence(&PresenceReading {
            room_id: "!open:example.test".to_owned(),
            people: 2,
            topic: Some("Raid night".to_owned()),
        });
        assert_eq!(
            shared.vm().snapshot().presence,
            Some(CallPresenceVm {
                room: RoomId::new("!open:example.test"),
                people: 2,
                topic: Some("Raid night".into()),
            })
        );
    }

    #[test]
    fn a_platform_without_screens_to_share_stays_so_through_a_call() {
        let shared = CallShared::new();
        assert!(!shared.vm().snapshot().cannot_share_screen);
        shared.show_no_screens();
        assert!(shared.vm().snapshot().cannot_share_screen);

        shared.publish_detail(detail_in("!room:example.org"));
        assert!(shared.vm().snapshot().cannot_share_screen);
    }

    fn endpoint() -> ObsEndpointVm {
        ObsEndpointVm {
            server: "http://127.0.0.1:8189/whip".to_owned(),
            key: photon_api::share::ObsKeyState::Ready,
        }
    }

    #[test]
    fn the_obs_endpoint_is_shown_and_survives_the_call_publishing() {
        let shared = CallShared::new();
        shared.show_obs(Some(endpoint()));
        assert_eq!(shared.vm().snapshot().obs_endpoint, Some(endpoint()));

        shared.publish_detail(detail_in("!room:example.org"));
        let vm = shared.vm().snapshot();
        assert_eq!(vm.obs_endpoint, Some(endpoint()));
        assert_eq!(vm.room, Some(RoomId::new("!room:example.org")));

        shared.show_obs(None);
        assert_eq!(shared.vm().snapshot().obs_endpoint, None);
        assert_eq!(
            shared.vm().snapshot().room,
            Some(RoomId::new("!room:example.org")),
            "the call is left as it was"
        );
    }

    #[test]
    fn saying_the_same_endpoint_again_publishes_nothing() {
        let shared = CallShared::new();
        shared.show_obs(Some(endpoint()));
        let version = shared.vm().version();
        shared.show_obs(Some(endpoint()));
        assert_eq!(shared.vm().version(), version);
    }
}
