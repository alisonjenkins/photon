//! Connects the UI to a [`ClientPort`] without blocking the Bevy thread.
//!
//! The UI writes request [`Message`]s. The systems here hand each one to the
//! [`AsyncBridge`](crate::runtime::AsyncBridge); when the future finishes, its completion
//! updates the state resources ([`SessionShown`], [`RoomOpenState`]) that the
//! panels read. Nothing here holds a lock or waits.
//!
//! Secrets: the password is moved into [`SessionControl::sign_in_password`], then into the
//! future; the port drops (and so zeroes) it as soon as the client has it.

use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use photon_client::{MentionTarget as ClientMentionTarget, TimelineItem};
use photon_api::emoji::PickedEmoji;
use photon_api::media::MediaKey;

use crate::client_port::{ClientPort, ClientPortError, OpenedRoom};
use crate::runtime::{AsyncBridge, Reply};
use photon_api::drafts::{MentionSpan, MentionTarget};
use photon_api::ids::{RoomId, UserId};
use photon_api::profiles::ProfilesApi;
use photon_api::rooms::{RoomsApi, RoomsFailure};
use photon_api::session::{
    Session, SessionFailure, SessionState, SessionVm, SignedOut, UserSummary,
};
use photon_api::timeline::{
    FileToSend, OutgoingMessage, SendFileFailed, ThreadFailed, TimelineApi, TimelineError,
};
use photon_core::Core;
use photon_core::links;
use photon_core::links::LinkTarget;
use photon_core::links::RoomRef;

mod create_room;
mod encryption;
mod history;
mod invites;
mod members;
mod mentions;
mod presence;
mod profile;
mod receipts;
mod rooms;
mod session;
mod start_dm;
mod sync;
mod typing;
mod voice;

pub use create_room::{CreateRoomBridgePlugin, CreateRoomRequested};
pub use encryption::{
    EncryptionBridgePlugin, EncryptionMirrorSet, RecoveryBusy, RecoveryFlow,
    RefreshEncryptionRequested, RestoreRecoveryRequested, SetupRecoveryRequested,
    StartVerificationRequested, VerificationCommandRequested, VerificationFlow,
    VerificationSession,
};
pub use history::{HistoryBridgePlugin, HistoryState, LoadOlderRequested};
pub use invites::{AnswerInviteRequested, InviteBridgePlugin};
pub use members::{CloseMembersRequested, MembersBridgePlugin, ToggleMembersRequested};
pub use mentions::follow_caret as follow_mention_caret;
pub use presence::{DesktopIdle, MyPresenceShown, PresenceBridgePlugin, SetPresenceRequested};
pub use profile::{
    CloseProfileRequested, OpenProfileRequested, ProfileBridgePlugin, ProfileSaved,
    SaveProfileRequested,
};
pub use receipts::{ReadReceiptBridgePlugin, ReadReceiptState};
pub use rooms::RoomsMirrored;
pub use session::SessionControl;
pub use start_dm::{StartDmBridgePlugin, StartDmRequested};
pub use sync::SyncState;
pub(crate) use sync::poll_sync;
pub use typing::{TypingBridgePlugin, TypingState};
pub use voice::VoiceBridgePlugin;

/// The port the app talks to. `Send + Sync` because Bevy stores resources across threads.
#[derive(Resource, Clone)]
pub struct ClientHandle(
    Arc<dyn ClientPort + Send + Sync>,
    Arc<AppCore>,
    Arc<Mutex<Option<Session<SignedOut>>>>,
);

/// The core the app signs in through, over the same port as [`ClientHandle`].
pub type AppCore = Core<Arc<dyn ClientPort + Send + Sync>>;

impl ClientHandle {
    #[must_use]
    pub fn new(port: Arc<dyn ClientPort + Send + Sync>) -> Self {
        let (core, entry) = Core::new(Arc::clone(&port));
        Self(port, Arc::new(core), Arc::new(Mutex::new(Some(entry))))
    }

    /// A handle whose core keeps its settings in `settings`, and the emoji last reacted with
    /// in `recent_emoji`, both read back on the next launch. With no file the recent emoji
    /// live only in memory.
    #[must_use]
    pub fn with_settings(
        port: Arc<dyn ClientPort + Send + Sync>,
        settings: photon_core::settings::SettingsService,
        recent_emoji: Option<std::path::PathBuf>,
    ) -> Self {
        let (core, entry) = Core::new(Arc::clone(&port));
        let mut core = core.with_settings(settings);
        if let Some(file) = recent_emoji {
            core = core.with_recent_emoji_file(file);
        }
        Self(port, Arc::new(core), Arc::new(Mutex::new(Some(entry))))
    }

    /// The signed-out session the core was built with: `Some` once, for the driver.
    fn take_entry(&self) -> Option<Session<SignedOut>> {
        self.2.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// The core, for what has moved behind `photon_api`.
    #[must_use]
    pub const fn core(&self) -> &Arc<AppCore> {
        &self.1
    }

    /// The port itself, for code that runs off the Bevy thread (the call owner).
    #[must_use]
    pub fn port(&self) -> Arc<dyn ClientPort + Send + Sync> {
        Arc::clone(&self.0)
    }
}

/// Ask to open a room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct OpenRoomRequested {
    pub room_id: String,
}

/// Ask to send a plain-text message to the open room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SendMessageRequested {
    pub room_id: String,
    pub body: String,
    /// The root event id of the open thread to reply in, or `None` for the room itself.
    pub thread_root: Option<String>,
    /// The event id of the room message this answers, or `None` for a plain message. Ignored
    /// inside a thread.
    pub in_reply_to: Option<String>,
    /// The people the message mentions, by where their names sit in `body`.
    pub mentions: Vec<photon_client::Mention>,
}

/// Ask to add this account's `key` reaction to an event of the open room, or take it back.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct ToggleReactionRequested {
    pub room_id: String,
    pub event_id: String,
    pub key: String,
}

/// Ask to replace the text of this account's message `event_id` in the open room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct EditMessageRequested {
    pub room_id: String,
    pub event_id: String,
    pub body: String,
}

/// Ask to send a file the user picked to the open room.
///
/// It goes to the thread at `thread_root` when one is open there. It goes through
/// [`OutgoingState`] like a message, but a sent file leaves the composer's text alone.
#[derive(Message, Clone, PartialEq, Eq)]
pub struct SendFileRequested {
    pub room_id: String,
    pub thread_root: Option<String>,
    pub filename: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for SendFileRequested {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendFileRequested")
            .field("room_id", &self.room_id)
            .field("thread_root", &self.thread_root)
            .field("filename", &self.filename)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// Ask to delete this account's message `event_id` in the open room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct DeleteMessageRequested {
    pub room_id: String,
    pub event_id: String,
}

/// Ask to open the thread at the event `root` in the open room, replacing any open thread.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct OpenThreadRequested {
    pub room_id: String,
    pub root: String,
}

/// Ask to close the open thread and go back to the room's timeline.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CloseThreadRequested;

/// Ask to sign the account out of the homeserver and forget it on this device.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct SignOutRequested;

/// Internal: sign-in finished, load the room list.
#[derive(Message, Debug, Clone, Copy)]
struct LoadRoomList;

/// The text to show under the sign-in form, if the latest attempt failed.
#[derive(Resource, Debug, Default)]
pub struct SignInError(pub Option<SessionFailure>);

/// The core's session view, mirrored for Bevy systems; written only by `mirror_session`.
#[derive(Resource, Debug, Clone, Default)]
pub struct SessionShown(SessionVm);

impl SessionShown {
    /// A shown session holding `vm`, for tests that fake the core's session.
    #[cfg(any(test, feature = "test-control", feature = "fake"))]
    #[must_use]
    pub const fn from_vm(vm: SessionVm) -> Self {
        Self(vm)
    }

    #[must_use]
    pub const fn vm(&self) -> &SessionVm {
        &self.0
    }

    #[must_use]
    pub const fn is_signed_in(&self) -> bool {
        matches!(self.0.state, SessionState::SignedIn)
    }

    /// Nobody is signed in and nothing is under way: a sign-in may start.
    #[must_use]
    pub const fn is_signed_out(&self) -> bool {
        matches!(
            self.0.state,
            SessionState::SignedOut | SessionState::Failed(_)
        )
    }

    /// A sign-in or a sign-out is under way; nothing may start another until it ends.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(
            self.0.state,
            SessionState::SigningIn | SessionState::SigningOut
        )
    }

    #[must_use]
    pub const fn user(&self) -> Option<&UserSummary> {
        self.0.user.as_ref()
    }

    #[must_use]
    pub const fn failure(&self) -> Option<&SessionFailure> {
        match &self.0.state {
            SessionState::Failed(failure) => Some(failure),
            _ => None,
        }
    }
}

/// Where opening a room stands: the core's `RoomOpenState`, copied by `mirror_room_open`.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub enum RoomOpenState {
    #[default]
    Idle,
    Opening {
        room_id: String,
    },
    Open(OpenedRoom),
    Failed {
        room_id: String,
        error: RoomsFailure,
    },
    /// The account is invited to the room and has not answered: it has no timeline to show.
    Invited {
        room_id: String,
    },
}

impl From<&photon_api::rooms::RoomOpenState> for RoomOpenState {
    fn from(open: &photon_api::rooms::RoomOpenState) -> Self {
        use photon_api::rooms::RoomOpenState as Core;
        match open {
            Core::Idle => Self::Idle,
            Core::Opening { room } => Self::Opening {
                room_id: room.to_string(),
            },
            Core::Open { room } => Self::Open(OpenedRoom {
                room_id: room.to_string(),
            }),
            Core::Failed { room, failure } => Self::Failed {
                room_id: room.to_string(),
                error: failure.clone(),
            },
            Core::Invited { room } => Self::Invited {
                room_id: room.to_string(),
            },
        }
    }
}

/// The open room's timeline as the UI sees it.
#[derive(Resource, Debug, Default)]
pub struct TimelineState {
    /// The room the items belong to; `None` before any room is opened.
    pub room_id: Option<String>,
    pub items: Vec<TimelineItem>,
    pub error: Option<ClientPortError>,
    /// The items have had the open timeline's first `Reset`. Until then the core drops batches
    /// from the timeline the room had before it was opened again: they describe a list this
    /// one no longer is.
    pub synced: bool,
    /// The event the "New messages" line goes above, as the core placed it; `None` for no line.
    pub new_messages_line: Option<String>,
    /// How many messages came in from the line on.
    pub new_messages: usize,
    /// The account may delete other people's messages in the room.
    pub redact_others: bool,
    /// The runs of room notices the core folds under a summary.
    pub folds: Vec<photon_api::timeline::NoticeFold>,
    /// The version of the core's timeline view-model the items were last copied at.
    pub mirrored: u64,
}

/// A thread: its room and the event id of its root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRef {
    pub room_id: String,
    pub root: String,
}

/// The open thread as the UI sees it, copied from the core: its root, then its replies.
#[derive(Resource, Debug, Default)]
pub struct ThreadState {
    /// The thread the items belong to; `None` while the room's own timeline is shown.
    pub open: Option<ThreadRef>,
    pub items: Vec<TimelineItem>,
    pub error: Option<ThreadFailed>,
    /// The version of the core's thread view-model the items were last copied at.
    pub mirrored: u64,
}

impl ThreadState {
    /// The root of the thread open in `room_id`, which is where the composer sends; `None`
    /// when no thread is open there.
    #[must_use]
    pub fn root_in(&self, room_id: &str) -> Option<String> {
        self.open
            .as_ref()
            .filter(|open| open.room_id == room_id)
            .map(|open| open.root.clone())
    }
}

/// Where sending a message stands. The composer clears its input when `sent` goes up and
/// shows `error` otherwise.
#[derive(Resource, Debug, Default)]
pub struct OutgoingState {
    /// A file is being sent. Text goes through the core and is counted in `texts_pending`.
    pub in_flight: bool,
    /// Messages asked for that the client has not yet accepted.
    pub texts_pending: usize,
    /// What the core last said, so [`mirror_outgoing`] writes only on change.
    pub mirrored: photon_api::timeline::OutgoingStatus,
    /// How many messages the client has accepted.
    pub sent: u64,
    /// How many files the client has accepted. Kept apart from `sent`, which clears the
    /// composer's text.
    pub files_sent: u64,
    /// Why the latest send failed; cleared when the next one starts.
    pub error: Option<ClientPortError>,
}

/// The bridge's systems. Anything that reads the state they write runs after this set.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct BridgeSet;

/// Registers the messages, state and systems. Needs [`ClientHandle`] and the
/// [`RuntimePlugin`](crate::runtime::RuntimePlugin).
#[derive(Debug, Default, Clone, Copy)]
pub struct ClientBridgePlugin;

impl Plugin for ClientBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenRoomRequested>()
            .add_message::<SendMessageRequested>()
            .add_message::<SendFileRequested>()
            .add_message::<ToggleReactionRequested>()
            .add_message::<EditMessageRequested>()
            .add_message::<DeleteMessageRequested>()
            .add_message::<OpenThreadRequested>()
            .add_message::<CloseThreadRequested>()
            .add_message::<SignOutRequested>()
            .add_message::<LoadRoomList>()
            .init_resource::<SessionShown>()
            .init_resource::<SignInError>()
            .init_resource::<session::SessionDriver>()
            .init_resource::<RoomsMirrored>()
            .init_resource::<crate::frontend::BevyFrontend>()
            .init_resource::<RoomOpenState>()
            .init_resource::<TimelineState>()
            .init_resource::<ThreadState>()
            .init_resource::<OutgoingState>()
            .init_resource::<RoomsToOpen>()
            .init_resource::<FileSending>()
            .add_systems(First, session::take_session_token)
            .add_systems(
                Update,
                (
                    session::start_session,
                    session::poll_session_ended,
                    session::handle_sign_out,
                    session::mirror_session,
                    rooms::load_room_list,
                    rooms::poll_room_list,
                    rooms::mirror_rooms,
                    open_answered_rooms,
                    handle_open_room,
                    mirror_room_open,
                    forward_focus,
                    poll_timeline,
                    handle_close_thread,
                    handle_open_thread,
                    mirror_thread,
                    (
                        handle_send_message,
                        handle_send_file,
                        take_file_sent,
                        mirror_outgoing,
                    )
                        .chain(),
                    handle_toggle_reaction,
                    (handle_edit_message, handle_delete_message),
                )
                    .chain()
                    .in_set(BridgeSet),
            );
    }
}

/// What a press of the single sign-on button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsoPress {
    /// Nothing is running: start an attempt.
    Start,
    /// A single sign-on attempt is waiting on the browser: cancel it and start again. The
    /// old browser tab may be closed, or on the wrong server.
    Replace,
    /// A password sign-in or a sign-out is running: leave it be.
    Ignore,
}

/// Decide a single sign-on press from the sign-in state and whether an attempt is waiting.
#[must_use]
pub const fn sso_press(state: &SessionState, sso_running: bool) -> SsoPress {
    match state {
        SessionState::SigningIn if sso_running => SsoPress::Replace,
        SessionState::SigningIn | SessionState::SigningOut => SsoPress::Ignore,
        _ => SsoPress::Start,
    }
}

/// Empty everything the signed-in screens showed, so the next account starts clean.
fn forget_signed_in_state(world: &mut World) {
    world.insert_resource(TimelineState::default());
    world.resource::<ClientHandle>().core().show_room(None);
    world.insert_resource(ThreadState::default());
    world.insert_resource(OutgoingState::default());
}

/// Requests that make or find a room, such as creating one or starting a direct message,
/// whose answer is still to come. Each room is opened when its answer arrives.
#[derive(Resource, Default)]
pub(crate) struct RoomsToOpen(Vec<Reply<Result<RoomId, RoomsFailure>>>);

impl RoomsToOpen {
    pub(crate) fn push(&mut self, reply: Reply<Result<RoomId, RoomsFailure>>) {
        self.0.push(reply);
    }
}

/// Open each room whose request has answered. A failure needs nothing here: the core records
/// it and the dialog that asked shows it.
fn open_answered_rooms(
    mut waiting: ResMut<RoomsToOpen>,
    mut opens: MessageWriter<OpenRoomRequested>,
) {
    if waiting.0.is_empty() {
        return;
    }
    waiting.0.retain_mut(|reply| match reply.try_take() {
        Ok(None) => true,
        Ok(Some(Ok(room))) => {
            opens.write(OpenRoomRequested {
                room_id: room.to_string(),
            });
            false
        }
        Ok(Some(Err(_))) | Err(_) => false,
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn handle_open_room(
    mut requests: MessageReader<OpenRoomRequested>,
    mut timeline: ResMut<TimelineState>,
    client: Res<ClientHandle>,
    driver: Res<session::SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    // Only the latest request matters; opening is cheap to redo.
    let Some(request) = requests.read().last() else {
        return;
    };
    let room_id = request.room_id.clone();
    // The old room's items must not show under the new room's name.
    *timeline = TimelineState {
        room_id: Some(room_id.clone()),
        ..TimelineState::default()
    };
    client.core().show_room(Some(&room_id));
    let room = match client.1.parse_room_id(&room_id) {
        Ok(room) => room,
        Err(failure) => {
            client.core().reject_open_room(&room_id, failure);
            return;
        }
    };
    let Some(session) = driver.signed_in() else {
        client
            .core()
            .reject_open_room(&room_id, RoomsFailure::NotSignedIn);
        return;
    };
    // The core keeps where the open stands; `mirror_room_open` shows it.
    let opening = client.1.open_room(session, room);
    bridge.run(async move {
        // The core records the result and logs it.
        let _ = opening.await;
    });
}

/// Show the core's open-room state, once per change of the rooms view.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn mirror_room_open(
    client: Res<ClientHandle>,
    mut state: ResMut<RoomOpenState>,
    mut seen: Local<Option<u64>>,
) {
    let rooms = client.core().rooms();
    let version = rooms.version();
    if *seen == Some(version) {
        return;
    }
    *seen = Some(version);
    let shown = RoomOpenState::from(&rooms.snapshot().open);
    if *state != shown {
        *state = shown;
    }
}

/// Tells the core when the user can or cannot see the app: some window has focus, or there
/// are no windows to have it. Runs only when a window changed.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn forward_focus(
    windows: Query<&Window>,
    changed: Query<(), Changed<Window>>,
    client: Res<ClientHandle>,
    mut told: Local<Option<bool>>,
) {
    if told.is_some() && changed.is_empty() {
        return;
    }
    let focused = windows.is_empty() || windows.iter().any(|window| window.focused);
    if told.replace(focused) != Some(focused) {
        client.core().focus_changed(focused);
        client.core().looks_at_people(focused);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn poll_timeline(
    shown: Res<SessionShown>,
    client: Res<ClientHandle>,
    mut timeline: ResMut<TimelineState>,
) {
    if !shown.is_signed_in() {
        return;
    }
    let core = client.core();
    core.pump();
    mirror_rows(core, &mut timeline);
}

/// Copy the core's timeline into `timeline` if it changed since the last copy.
fn mirror_rows(core: &AppCore, timeline: &mut TimelineState) {
    let version = core.timeline().version();
    if timeline.mirrored == version {
        return;
    }
    timeline.mirrored = version;
    let service = core.timeline_service();
    timeline.items = service.items();
    timeline.synced = service.synced();
    timeline.redact_others = service.redact_others();
    let vm = core.timeline().snapshot();
    timeline.new_messages_line = vm.new_messages_line.as_ref().map(ToString::to_string);
    timeline.new_messages = vm.new_messages;
    timeline.folds = vm.folds.to_vec();
    timeline.error = vm.failure.map(|failure| ClientPortError::Failed {
        operation: "Updating the timeline",
        source: Box::new(failure),
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_close_thread(
    mut requests: MessageReader<CloseThreadRequested>,
    client: Res<ClientHandle>,
) {
    if requests.read().last().is_some() {
        client.core().close_thread();
    }
}

/// Ask the core to open the latest thread asked for. The core records how it went; a
/// failure shows through [`mirror_thread`].
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_open_thread(
    mut requests: MessageReader<OpenThreadRequested>,
    client: Res<ClientHandle>,
    driver: Res<session::SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    // Only the latest request matters; opening is cheap to redo.
    let Some(request) = requests.read().last() else {
        return;
    };
    let core = client.core();
    let Some(session) = driver.signed_in() else {
        tracing::debug!("a thread was asked for with nobody signed in");
        return;
    };
    if core
        .timeline()
        .snapshot()
        .room
        .as_ref()
        .map(photon_api::RoomId::as_str)
        != Some(request.room_id.as_str())
    {
        tracing::warn!(room_id = %request.room_id, "a thread was asked for in a room that is not open");
        return;
    }
    let Some(root) = core.parse_event_id(&request.root) else {
        tracing::warn!("the root of the thread to open is not an event id");
        return;
    };
    let opening = core.open_thread(session, &root);
    bridge.run(async move {
        // The core records the result and logs it.
        let _ = opening.await;
    });
}

/// Copy the core's open thread into [`ThreadState`] when it changed since the last copy.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_thread(client: Res<ClientHandle>, mut thread: ResMut<ThreadState>) {
    let core = client.core();
    let version = core.thread().version();
    if thread.mirrored == version {
        return;
    }
    let vm = core.thread().snapshot();
    *thread = ThreadState {
        open: vm
            .room
            .as_ref()
            .zip(vm.root.as_ref())
            .map(|(room, root)| ThreadRef {
                room_id: room.to_string(),
                root: root.to_string(),
            }),
        items: core.thread_service().items(),
        error: vm.failure,
        mirrored: version,
    };
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.send_message", skip_all)]
fn handle_send_message(
    mut requests: MessageReader<SendMessageRequested>,
    mut outgoing: ResMut<OutgoingState>,
    driver: Res<session::SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    for request in requests.read() {
        let core = client.core();
        let Some(session) = driver.signed_in() else {
            tracing::debug!("a message was asked for with nobody signed in");
            continue;
        };
        if core
            .timeline()
            .snapshot()
            .room
            .as_ref()
            .map(photon_api::RoomId::as_str)
            != Some(request.room_id.as_str())
        {
            // The composer belongs to the open room, so this should never happen; say so
            // rather than lose the message without a word.
            tracing::warn!(room_id = %request.room_id, "a message was asked for a room that is not open");
            outgoing.error = Some(send_failed());
            continue;
        }
        let Some(message) = outgoing_message(core, request) else {
            outgoing.error = Some(send_failed());
            continue;
        };
        let sending = core.send(session, message);
        // The core records the outcome and wakes the UI; nothing is left to do with it here.
        bridge.spawner().spawn(async move {
            let _ = sending.await;
        });
    }
}

/// The error shown when a message could not be handed to the core at all.
fn file_failed(error: SendFileFailed) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Sending a file",
        source: Box::new(error),
    }
}

fn file_not_sent() -> ClientPortError {
    file_failed(SendFileFailed::Failed)
}

fn send_failed() -> ClientPortError {
    ClientPortError::Failed {
        operation: "Sending the message",
        source: Box::new(TimelineError::Failed {
            operation: "Sending the message",
        }),
    }
}

/// The core's form of `request`, or `None` when an id in it is not one.
fn outgoing_message(core: &AppCore, request: &SendMessageRequested) -> Option<OutgoingMessage> {
    let event = |field: &'static str, text: Option<&str>| {
        text.map_or(Some(None), |text| {
            let id = core.parse_event_id(text);
            if id.is_none() {
                tracing::warn!(field, "an id in a message to send is not an event id");
            }
            id.map(Some)
        })
    };
    let mentions = request
        .mentions
        .iter()
        .map(|mention| {
            let target = match &mention.target {
                ClientMentionTarget::Room => Some(MentionTarget::Room),
                ClientMentionTarget::Group(members) => Some(MentionTarget::Group(
                    members.iter().map(|id| UserId::new(id.as_str())).collect(),
                )),
                ClientMentionTarget::Emoji(emoji) => Some(MentionTarget::Emoji(PickedEmoji {
                    picture: MediaKey::new(emoji.address.as_str()),
                    name: emoji.name.as_str().into(),
                    says: emoji.says.as_str().into(),
                })),
                ClientMentionTarget::RoomLink(href) => match links::classify(href) {
                    Some(LinkTarget::Room {
                        room: RoomRef::Id(room),
                        ..
                    }) => Some(MentionTarget::OtherRoom(RoomId::new(room.as_str()))),
                    _ => None,
                },
                ClientMentionTarget::User(user_id) => {
                    let user = core.parse_user_id(user_id);
                    if user.is_none() {
                        tracing::warn!(
                            field = "mentions",
                            "an id in a message to send is not a user id"
                        );
                    }
                    user.map(MentionTarget::User)
                }
            };
            Some(MentionSpan {
                start: mention.start,
                end: mention.end,
                target: target?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(OutgoingMessage {
        body: request.body.clone(),
        thread_root: event("thread_root", request.thread_root.as_deref())?,
        in_reply_to: event("in_reply_to", request.in_reply_to.as_deref())?,
        mentions,
        style: photon_api::timeline::MessageStyle::default(),
    })
}

/// Copy the core's outgoing status into [`OutgoingState`] when it changed. Sends that go
/// through the core are only ever recorded here.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_outgoing(client: Res<ClientHandle>, mut outgoing: ResMut<OutgoingState>) {
    let status = client.core().timeline().snapshot().outgoing.clone();
    if status == outgoing.mirrored {
        return;
    }
    outgoing.texts_pending = status.pending;
    outgoing.sent = status.sent;
    match (&status.error, &outgoing.mirrored.error) {
        (Some(error), _) => {
            outgoing.error = Some(ClientPortError::Failed {
                operation: "Sending the message",
                source: Box::new(*error),
            });
        }
        (None, Some(_)) => outgoing.error = None,
        (None, None) => {}
    }
    outgoing.mirrored = status;
}

/// The file send under way, if any. `OutgoingState::in_flight` allows one at a time.
#[derive(Resource, Default)]
struct FileSending(Option<Reply<Result<(), SendFileFailed>>>);

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.send_file", skip_all)]
fn handle_send_file(
    mut requests: ResMut<Messages<SendFileRequested>>,
    mut outgoing: ResMut<OutgoingState>,
    mut sending: ResMut<FileSending>,
    driver: Res<session::SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    // Drained, not read, so each file's bytes move into the send.
    for request in requests.drain() {
        if outgoing.in_flight {
            continue;
        }
        let core = client.core();
        let Some(session) = driver.signed_in() else {
            tracing::debug!("a file was asked for with nobody signed in");
            outgoing.error = Some(file_not_sent());
            continue;
        };
        if core
            .timeline()
            .snapshot()
            .room
            .as_ref()
            .map(photon_api::RoomId::as_str)
            != Some(request.room_id.as_str())
        {
            tracing::warn!(room_id = %request.room_id, "a file was asked for a room that is not open");
            outgoing.error = Some(file_not_sent());
            continue;
        }
        let thread_root = match request.thread_root.as_deref() {
            None => None,
            Some(root) => {
                let Some(root) = core.parse_event_id(root) else {
                    tracing::warn!("the root of the thread to send a file in is not an event id");
                    outgoing.error = Some(file_not_sent());
                    continue;
                };
                Some(root)
            }
        };
        outgoing.in_flight = true;
        outgoing.error = None;
        let send = core.send_file(
            session,
            FileToSend {
                filename: request.filename,
                bytes: request.bytes,
                caption: None,
                thread_root,
                in_reply_to: None,
            },
        );
        sending.0 = Some(bridge.request(send));
    }
}

/// Count the file once the client accepts it, or show why it did not.
fn take_file_sent(mut sending: ResMut<FileSending>, mut outgoing: ResMut<OutgoingState>) {
    let Some(reply) = sending.0.as_mut() else {
        return;
    };
    let result = match reply.try_take() {
        Ok(None) => return,
        Ok(Some(result)) => result.map_err(file_failed),
        Err(_) => Err(send_failed()),
    };
    sending.0 = None;
    outgoing.in_flight = false;
    match result {
        Ok(()) => outgoing.files_sent = outgoing.files_sent.saturating_add(1),
        Err(error) => {
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "file not sent");
            outgoing.error = Some(error);
        }
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.toggle_reaction", skip_all)]
fn handle_toggle_reaction(
    mut requests: MessageReader<ToggleReactionRequested>,
    driver: Res<session::SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    for request in requests.read() {
        let core = client.core();
        let Some(session) = driver.signed_in() else {
            tracing::debug!("a reaction was asked for with nobody signed in");
            continue;
        };
        if core
            .timeline()
            .snapshot()
            .room
            .as_ref()
            .map(photon_api::RoomId::as_str)
            != Some(request.room_id.as_str())
        {
            tracing::warn!(room_id = %request.room_id, "a reaction was asked for a room that is not open");
            continue;
        }
        let Some(event) = core.parse_event_id(&request.event_id) else {
            tracing::warn!("an id in a reaction to toggle is not an event id");
            continue;
        };
        let toggling = core.react(session, &event, &request.key);
        // The core logs a failure and the chips follow the timeline; nothing is left to do
        // with the outcome here.
        bridge.spawner().spawn(async move {
            let _ = toggling.await;
        });
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.edit_message", skip_all)]
fn handle_edit_message(
    mut requests: ResMut<Messages<EditMessageRequested>>,
    client: Res<ClientHandle>,
    driver: Res<session::SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    // Drained, not read, so each new text moves into the edit.
    for request in requests.drain() {
        let core = client.core();
        let Some(session) = driver.signed_in() else {
            tracing::debug!("an edit was asked for with nobody signed in");
            continue;
        };
        let vm = core.timeline().snapshot();
        if vm.room.as_ref().map(photon_api::RoomId::as_str) != Some(request.room_id.as_str()) {
            tracing::warn!(room_id = %request.room_id, "an edit was asked for in a room that is not open");
            continue;
        }
        // The power to edit comes with the core's row of the message.
        let Some((event, cap)) = vm.rows.iter().find_map(|row| {
            row.event_id
                .as_ref()
                .filter(|event| event.as_str() == request.event_id)
                .zip(row.edit.as_ref())
        }) else {
            tracing::warn!(event_id = %request.event_id, "an edit was asked for a message that cannot be edited");
            continue;
        };
        let edit = core.edit(session, event, request.body, cap);
        // The edited row arrives in the timeline; the core logs a failure.
        bridge.run(async move {
            let _ = edit.await;
        });
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.delete_message", skip_all)]
fn handle_delete_message(
    mut requests: MessageReader<DeleteMessageRequested>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    for request in requests.read() {
        let delete = client
            .0
            .delete_message(request.room_id.clone(), request.event_id.clone(), None);
        // The row leaves the timeline when the delete lands; a failure is only logged.
        bridge.spawner().spawn(async move {
            if let Err(error) = delete.await {
                tracing::warn!(%error, cause = ?std::error::Error::source(&error), "message not deleted");
            }
        });
    }
}

#[cfg(test)]
mod sso_press_tests {
    use super::{SsoPress, sso_press};
    use photon_api::session::SessionState;

    #[test]
    fn a_press_when_signed_out_starts_single_sign_on() {
        assert_eq!(sso_press(&SessionState::SignedOut, false), SsoPress::Start);
    }

    /// A first press on the wrong server, or a closed browser tab, left the button dead until the
    /// five-minute wait ran out.
    #[test]
    fn a_press_while_single_sign_on_waits_on_the_browser_replaces_it() {
        assert_eq!(sso_press(&SessionState::SigningIn, true), SsoPress::Replace);
    }

    #[test]
    fn a_press_during_a_password_sign_in_or_a_sign_out_is_ignored() {
        assert_eq!(sso_press(&SessionState::SigningIn, false), SsoPress::Ignore);
        assert_eq!(sso_press(&SessionState::SigningOut, true), SsoPress::Ignore);
    }
}

#[cfg(test)]
mod session_shown_tests {
    use super::{SessionFailure, SessionShown, SessionVm};
    use photon_client::CorrelationId;
    use photon_api::UserId;
    use photon_api::session::{SessionState, UserSummary};

    fn shown(state: SessionState) -> SessionShown {
        let user = matches!(state, SessionState::SignedIn).then(|| UserSummary {
            user_id: UserId::new("@a:x"),
            session_id: CorrelationId::new(),
        });
        SessionShown(SessionVm { state, user })
    }

    #[test]
    fn the_default_shown_session_is_signed_out_with_no_user() {
        let shown = SessionShown::default();
        assert!(!shown.is_signed_in());
        assert!(!shown.is_busy());
        assert!(shown.user().is_none());
        assert!(shown.failure().is_none());
    }

    #[test]
    fn a_signed_out_session_is_neither_busy_nor_failed() {
        let shown = shown(SessionState::SignedOut);
        assert!(!shown.is_signed_in());
        assert!(!shown.is_busy());
        assert!(shown.failure().is_none());
    }

    #[test]
    fn a_session_being_signed_in_or_out_is_busy_and_not_signed_in() {
        for state in [SessionState::SigningIn, SessionState::SigningOut] {
            let shown = shown(state);
            assert!(!shown.is_signed_in());
            assert!(shown.is_busy());
            assert!(shown.failure().is_none());
        }
    }

    #[test]
    fn a_signed_in_session_has_its_user_and_is_not_busy() {
        let shown = shown(SessionState::SignedIn);
        assert!(shown.is_signed_in());
        assert!(!shown.is_busy());
        assert!(shown.user().is_some());
        assert!(shown.failure().is_none());
    }

    #[test]
    fn a_failed_session_shows_its_failure_and_is_not_signed_in() {
        let shown = shown(SessionState::Failed(SessionFailure::BadCredentials));
        assert!(!shown.is_signed_in());
        assert!(!shown.is_busy());
        assert!(matches!(
            shown.failure(),
            Some(SessionFailure::BadCredentials)
        ));
    }
}
