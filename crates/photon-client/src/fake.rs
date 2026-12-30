//! An in-memory stand-in for the client API the UI uses, so UI tests need no homeserver.
//!
//! Behind the `fake` feature. State lives in memory; any operation can be told to fail, and
//! then returns a [`FakeError`] instead of the SDK's errors, which cannot be built by hand.
//! No `matrix-sdk` type appears in this module's public surface.

#![allow(
    clippy::significant_drop_tightening,
    reason = "each method holds the one state lock for its whole body, on purpose"
)]

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::events::room::MediaSource;

mod server_page;
mod devices;
pub use devices::SignOutBy;
mod accounts;
mod link_device;
pub use link_device::{LINK_DIGITS, LINK_PAGE};
mod identity_reset;
pub use identity_reset::ResetBy;
mod phone;
pub use phone::{PHONE_CODE, PHONE_DIGITS};
mod forum;
mod groups;
mod image_packs;
mod reminders;
mod search;
mod timeouts;
mod find_server;

use photon_api::account_notify::{AccountNotify, NotifyChange};
use photon_api::keeping::Keeping;
use photon_api::room_access::{JoinChoice, RoomAccess, WhoJoins, WhoReads};
use photon_api::room_notify::{NotifyMode, RoomNotify};
use photon_api::room_rules::RoomAction;
use crate::{
    LinkedPage,
    SpaceChild, SpaceChildEdit, SpaceChildren,
    RoomThread,
    ThreadMessage,
    ThreadsPage,
    RoomFilesPart,
    SentFile,
    ChatEvent,
    ChatPart,
    Said,
    JoinRequest,
    JoinRequests,
    AddressChange, AddressEdit, AuthKind, BackupStatus, ChangedIdentity, CorrelationId, Decryption, EncryptionStatus, EventItem, EventRef,
    FoundRoom, Invited, ItemBody, ItemContent, ListedRoom, Media, MediaSize, MemberPowers,
    Membership, Moderation, NewPoll, NewRoom, OlderHistory, PinnedMessage, PinnedWords, Pins, Poll,
    PollAnswer, QuotedEvent, Reaction, RecoveryStatus, ReplyQuote, RoomAddresses, RoomDetails, RoomEdit,
    RoomEditPowers, RoomEntry, RoomKind, RoomLevels, RoomMember, RoomPage, RoomPrivacy, RoomSummary,
    SendFailure, SendState, Sender, Standing, StartDmError, SyncStatus, TimelineItem, UnreadCounts,
    VerificationState, dm_target,
};

/// Who gets into a room nobody changed.
const NEW_ROOM: RoomAccess = RoomAccess {
    joins: WhoJoins::Chosen(JoinChoice::Invited),
    reads: Some(WhoReads::Members),
    takes_requests: true,
    takes_spaces: true,
    keeps: Some(Keeping {
        asked: None,
        real: None,
    }),
};

const fn no_addresses() -> RoomAddresses {
    RoomAddresses {
        main: None,
        others: Vec::new(),
        listed: false,
    }
}

/// What a room nobody changed asks for, of an admin or of an ordinary member.
fn new_levels(admin: bool) -> RoomLevels {
    RoomLevels {
        own: if admin { 100 } else { 0 },
        everyone: 0,
        needed: RoomAction::ALL
            .into_iter()
            .map(|action| {
                let level = match action {
                    RoomAction::SendMessages | RoomAction::JoinCalls | RoomAction::Invite => 0,
                    RoomAction::ChangeAccess | RoomAction::ChangeRoles => 100,
                    _ => 50,
                };
                (action, level)
            })
            .collect(),
    }
}

/// The two of `rooms` that the page `since` names, or the first two.
fn page_of(rooms: &[&ListedRoom], since: Option<String>) -> RoomPage {
    const PAGE: usize = 2;
    let start: usize = since.and_then(|since| since.parse().ok()).unwrap_or(0);
    let end = start.saturating_add(PAGE);
    RoomPage {
        rooms: rooms
            .iter()
            .skip(start)
            .take(PAGE)
            .map(|room| (*room).clone())
            .collect(),
        next: (rooms.len() > end).then(|| end.to_string()),
    }
}

/// An operation of [`FakeClient`] that can be scripted to fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    AcceptIdentity,
    FindServer,
    ChangeAddresses,
    RoomAddresses,
    SignInPassword,
    SignInOauth,
    SignInPhone,
    Restore,
    SignOut,
    RoomList,
    OpenTimeline,
    PaginateBack,
    SendMessage,
    SendFile,
    Edits,
    Source,
    RetrySend,
    DeleteUnsent,
    VotePoll,
    EndPoll,
    CreatePoll,
    PlanCall,
    Forward,
    React,
    Edit,
    Redact,
    Report,
    FetchMedia,
    LinkPreview,
    MarkRead,
    Typing,
    CreateRoom,
    AcceptInvite,
    Inviter,
    PublicRooms,
    SpaceRooms,
    SpaceChildren,
    EditSpaceChild,
    LookUpRoom,
    JoinRoom,
    KeepDrafts,
    KeepScheduled,
    AskToJoin,
    TakeBackRequest,
    DeclineInvite,
    StartDm,
    EncryptionStatus,
    VerificationState,
    Recover,
    SetupRecovery,
    ChangeRecoveryKey,
    ExportRoomKeys,
    CheckRecoveryKey,
    ImportRoomKeys,
    ResetIdentity,
    RenewRecovery,
    Verify,
    RestartSync,
    Members,
    RoomDetails,
    Threads,
    RoomFiles,
    ChatHistory,
    Pins,
    Saved,
    SetPinned,
    AskForKey,
    SetSaved,
    EditRoom,
    AccountDevices,
    LinkDevice,
    RenameDevice,
    SignOutDevice,
    ServerPage,
    SetRoomNotify,
    ChangeAccountNotify,
    InviteUser,
    InvitedPeople,
    MemberPowers,
    Banned,
    Moderate,
    Profile,
    MutualRooms,
    SaveProfile,
    SetPresence,
    Presence,
    RoomName,
    LeaveRoom,
    TagRoom,
    MarkUnread,
    FindPeople,
    Friends,
    Ignored,
    SetFriend,
    SetIgnored,
    InvitesBlocked,
    BlockInvites,
    ShowMedia,
    SetShowMedia,
    EventContext,
    EventNear,
    PaginateForward,
    SearchMessages,
    Timeouts,
    Forum,
    SetPack,
    SetForum,
    Groups,
    ImagePacks,
}

/// Why a [`FakeClient`] operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FakeError {
    #[error("{operation:?} was scripted to fail: {message}")]
    Scripted {
        operation: Operation,
        message: String,
    },
    #[error("the username or password is wrong")]
    Rejected,
    #[error("{operation:?} needs a signed-in session")]
    SignedOut { operation: Operation },
    #[error("there is no saved session to restore")]
    NothingToRestore,
    #[error("there is no room {room_id}")]
    UnknownRoom { room_id: String },
    #[error("the room needs an invite")]
    NotInvited,
    #[error("there is no user {user_id}")]
    UnknownUser { user_id: String },
    #[error("the recovery key or passphrase is not valid")]
    InvalidRecoveryKey,
    #[error("there is no verification to do that on")]
    NoVerification,
    #[error("a key backup already exists")]
    BackupExists,
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("a direct message needs someone other than yourself")]
    OwnUserId,
    #[error("{room_id} is not a direct message")]
    NotDirect { room_id: String },
    #[error("there is no event {event_id} in {room_id}")]
    UnknownEvent { room_id: String, event_id: String },
    #[error("{event_id} in {room_id} is not this account's text message")]
    NotEditable { room_id: String, event_id: String },
    #[error("{event_id} in {room_id} is not this account's message")]
    NotDeletable { room_id: String, event_id: String },
    #[error("the edits of the deleted {event_id} in {room_id} are still there")]
    EditsLeft { room_id: String, event_id: String },
    #[error("no message {transaction_id} waits to be sent in {room_id}")]
    NotQueued {
        room_id: String,
        transaction_id: String,
    },
    #[error("there is no media {key}")]
    UnknownMedia { key: String },
}

/// A message reported with [`FakeClient::report`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeReport {
    pub room_id: String,
    pub event_id: String,
    pub reason: Option<String>,
}

/// The signed-in account, as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeSession {
    pub user_id: String,
    pub auth_kind: AuthKind,
    pub session_id: CorrelationId,
}

struct Failure {
    message: String,
    /// `None`: until cleared.
    remaining: Option<u32>,
}

/// The rooms' addresses.
#[derive(Default)]
struct Addresses {
    rooms: HashMap<String, RoomAddresses>,
    /// The homeserver refuses to list any room.
    lists_none: bool,
}

#[allow(clippy::struct_excessive_bools, reason = "switches a test sets, each on its own")]
struct State {
    password: Option<(String, String)>,
    oauth_user: String,
    /// The homeserver every server's name leads to.
    last_homeserver: Option<String>,
    server: crate::FoundServer,
    session: Option<FakeSession>,
    saved: Option<FakeSession>,
    accounts: accounts::Accounts,
    /// What was last kept of the drafts; it goes with the session.
    kept_drafts: Option<String>,
    /// What was last kept of the messages to send later; it goes with the session.
    kept_scheduled: Option<String>,
    rooms: Vec<RoomSummary>,
    timelines: HashMap<String, Vec<TimelineItem>>,
    reports: Vec<FakeReport>,
    /// Items older than each room's timeline, oldest first, that paging back reveals.
    history: HashMap<String, Vec<TimelineItem>>,
    /// The events deleted, in order, with the reason given for each.
    delete_reasons: Vec<(String, Option<String>)>,
    /// The next message deleted leaves its edits behind.
    edits_stay: bool,
    status: EncryptionStatus,
    session_verified: Option<bool>,
    verification: VerificationState,
    recovery_key: Option<String>,
    recovery_passphrase: Option<String>,
    flow_active: bool,
    incoming: Option<String>,
    session_ended: bool,
    /// A sync status change not yet read.
    sync_status: Option<SyncStatus>,
    /// An encryption status change not yet read.
    status_change: Option<EncryptionStatus>,
    sync_restarts: u32,
    /// The event each room was marked unread from, by room id, until it is read.
    unread_from: HashMap<String, String>,
    /// Read receipts sent, by room id.
    receipts: HashMap<String, u32>,
    /// The bytes of each file and room picture sent, oldest first.
    uploads: Vec<Vec<u8>>,
    /// The rooms whose last read receipt was private.
    read_in_private: HashSet<String>,
    failures: HashMap<Operation, Failure>,
    next_local: u64,
    /// Why the next own message is queued but not sent.
    next_unsent: Option<SendFailure>,
    /// The direct message room with each user, by user id.
    dms: HashMap<String, String>,
    known_people: Vec<crate::FoundUser>,
    fetched_people: Vec<crate::FoundUser>,
    /// Uploaded files' bytes, by `mxc://` URI.
    media: HashMap<String, Vec<u8>>,
    pages: HashMap<String, LinkedPage>,
    downloads_stop: bool,
    /// The last typing notice this account sent in each room.
    typing_sent: HashMap<String, bool>,
    /// Who has a new identity in each room.
    changed_identities: HashMap<String, Vec<ChangedIdentity>>,
    /// Rooms whose list in `changed_identities` was not read yet.
    unread_identities: HashSet<String>,
    /// Who else is typing in each room, not yet read.
    others_typing: HashMap<String, Vec<String>>,
    members: HashMap<String, Vec<RoomMember>>,
    /// The ids of the bots that keep each room going.
    bots: HashMap<String, Vec<String>>,
    /// The ids of the people the account ignores, sorted.
    ignored: BTreeSet<String>,
    /// The account's friends.
    friends: BTreeSet<String>,
    /// Whether every invite is refused; `None` for a homeserver that cannot.
    invites_blocked: Option<bool>,
    /// Which pictures show without asking.
    show_media: crate::ShowMedia,
    /// Who is banned from each room, by room id.
    banned: HashMap<String, Vec<RoomMember>>,
    /// What was done with [`FakeClient::moderate`], as (room id, user id, what), oldest first.
    moderated: Vec<(String, String, Moderation)>,
    /// Who was invited, as (room id, user id), oldest first.
    /// The room, who, and the message that went along.
    invited: Vec<(String, String, Option<String>)>,
    /// Rooms only their admins may invite to.
    no_invites: Vec<String>,
    /// Who sent the invites that say so, by room.
    inviters: HashMap<String, crate::Inviter>,
    /// The newest reply each thread was read up to, by its room and its root.
    threads_read: HashMap<(String, String), String>,
    /// How the homeserver has an identity reset proven.
    identity_reset: identity_reset::ResetBy,
    /// The ids of each room's pinned messages, oldest pin first.
    reminders: Vec<crate::Reminder>,
    timeouts: Vec<crate::Timeout>,
    /// The rooms that are forums.
    forums: HashSet<String>,
    groups: HashMap<String, Vec<crate::Group>>,
    /// The content of each pack of emoji.
    image_packs: std::collections::BTreeMap<crate::PackId, String>,
    used_packs: std::collections::BTreeSet<crate::PackId>,
    saved_later: Vec<crate::SavedRef>,
    pinned: HashMap<String, Vec<String>>,
    /// What comes of asking for a key.
    key_asked: crate::KeyAsked,
    /// Each room's topic, by room id.
    topics: HashMap<String, String>,
    /// Who may join and read a room that is not as [`NEW_ROOM`].
    access: HashMap<String, RoomAccess>,
    /// The spaces whose members may join a room, by room id.
    let_in: HashMap<String, Vec<String>>,
    /// The power levels of a room that is not as [`new_levels`].
    levels: HashMap<String, RoomLevels>,
    /// The addresses of each room that has any, or is listed.
    addresses: Addresses,
    /// The account's sessions.
    devices: Vec<crate::AccountDevice>,
    new_devices: devices::NewDevices,
    /// How the homeserver has sessions signed out.
    device_sign_out: devices::SignOutBy,
    linking: link_device::Linking,
    /// Fires when the phone does what a sign-in waits for.
    phone: Option<futures_channel::oneshot::Sender<()>>,
    /// The homeserver's account page, if it has one.
    server_page: Option<String>,
    /// What was chosen for a room's notifications; every room's default is all messages.
    room_notify: HashMap<String, NotifyMode>,
    account_notify: AccountNotify,
    /// Who the user directory knows.
    directory: Vec<crate::FoundUser>,
    /// Each space's rooms, by the space's id.
    space_rooms: HashMap<String, Vec<ListedRoom>>,
    /// What each space holds, by the space's id.
    space_children: HashMap<String, SpaceChildren>,
    /// The homeserver's directory of public rooms, in its order.
    public_rooms: Vec<ListedRoom>,
    /// Rooms on other servers, by the address that finds them.
    elsewhere: HashMap<String, FoundRoom>,
    /// Who asks to join each room.
    asking: HashMap<String, Vec<JoinRequest>>,
    /// The rooms this account asked to join, and what it said.
    requests: Vec<(String, Option<String>)>,
    /// The newest message each room notified about, and its newest mention, by whether it is one.
    notified: HashMap<(String, bool), String>,
    /// Each user's profile fields, by user id.
    profiles: HashMap<String, serde_json::Map<String, serde_json::Value>>,
    /// The presence last set for the signed-in user; `None` until one is set.
    presence: Option<crate::OwnPresence>,
    /// Whether the server has MSC3026 busy presence.
    busy_presence: bool,
    /// Others' presence, by user id; offline when not set.
    seen_presence: HashMap<String, crate::SeenPresence>,
}

impl State {
    /// The rooms of the list that `user_id` is a member of.
    fn rooms_with(&self, user_id: &str) -> Vec<String> {
        self.rooms
            .iter()
            .filter(|room| {
                self.members
                    .get(&room.room_id)
                    .is_some_and(|members| members.iter().any(|member| member.user_id == user_id))
            })
            .map(|room| room.room_id.clone())
            .collect()
    }

    /// Take `room_id` off the list with its timeline, as a left room goes.
    fn drop_room(&mut self, room_id: &str) -> Result<(), FakeError> {
        let before = self.rooms.len();
        self.rooms.retain(|room| room.room_id != room_id);
        if self.rooms.len() == before {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        self.timelines.remove(room_id);
        self.history.remove(room_id);
        Ok(())
    }
}

/// What one [`FakeClient::paginate_back`] revealed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderPage {
    /// The revealed items, oldest first; they now head the room's timeline.
    pub items: Vec<TimelineItem>,
    /// No older items are left.
    pub reached_start: bool,
}

/// A fake homeserver-backed client. Cheap to clone; clones share one state.
#[derive(Clone)]
pub struct FakeClient {
    state: Arc<Mutex<State>>,
}

impl fmt::Debug for FakeClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeClient").finish_non_exhaustive()
    }
}

impl Default for FakeClient {
    fn default() -> Self {
        Self::new()
    }
}

/// The encryption status of an account nothing was done with.
const NOT_SET_UP: EncryptionStatus = EncryptionStatus {
    recovery: RecoveryStatus::Unknown,
    backup: BackupStatus::Disabled,
    older_history: OlderHistory::Unknown,
};

impl FakeClient {
    /// No account, no rooms; encryption status unknown.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                password: None,
                oauth_user: "@oauth:example.org".to_owned(),
                last_homeserver: None,
                server: find_server::everything(),
                session: None,
                saved: None,
                accounts: accounts::Accounts::default(),
                kept_drafts: None,
                kept_scheduled: None,
                rooms: Vec::new(),
                timelines: HashMap::new(),
                reports: Vec::new(),
                history: HashMap::new(),
                delete_reasons: Vec::new(),
                edits_stay: false,
                status: NOT_SET_UP,
                session_verified: None,
                verification: VerificationState::Requested,
                recovery_key: None,
                recovery_passphrase: None,
                flow_active: false,
                incoming: None,
                session_ended: false,
                sync_status: None,
                status_change: None,
                sync_restarts: 0,
                unread_from: HashMap::new(),
                receipts: HashMap::new(),
                uploads: Vec::new(),
                read_in_private: HashSet::new(),
                failures: HashMap::new(),
                next_local: 0,
                next_unsent: None,
                dms: HashMap::new(),
                known_people: Vec::new(),
                fetched_people: Vec::new(),
                media: HashMap::new(),
                pages: HashMap::new(),
                downloads_stop: false,
                typing_sent: HashMap::new(),
                changed_identities: HashMap::new(),
                unread_identities: HashSet::new(),
                others_typing: HashMap::new(),
                members: HashMap::new(),
                bots: HashMap::new(),
                identity_reset: identity_reset::ResetBy::default(),
                ignored: BTreeSet::new(),
                friends: BTreeSet::new(),
                invites_blocked: Some(false),
                show_media: crate::ShowMedia::default(),
                banned: HashMap::new(),
                moderated: Vec::new(),
                space_rooms: HashMap::new(),
                space_children: HashMap::new(),
                public_rooms: Vec::new(),
                elsewhere: HashMap::new(),
                asking: HashMap::new(),
                requests: Vec::new(),
                notified: HashMap::new(),
                invited: Vec::new(),
                no_invites: Vec::new(),
                inviters: HashMap::new(),
                threads_read: HashMap::new(),
                reminders: Vec::new(),
                timeouts: Vec::new(),
                forums: HashSet::new(),
                groups: HashMap::new(),
                image_packs: std::collections::BTreeMap::new(),
                used_packs: std::collections::BTreeSet::new(),
                saved_later: Vec::new(),
                pinned: HashMap::new(),
                topics: HashMap::new(),
                access: HashMap::new(),
                let_in: HashMap::new(),
                levels: HashMap::new(),
                addresses: Addresses::default(),
                room_notify: HashMap::new(),
                account_notify: AccountNotify {
                    direct: Some(NotifyMode::All),
                    groups: Some(NotifyMode::All),
                    everyone: Some(true),
                    keywords: Vec::new(),
                    muted: Vec::new(),
                },
                profiles: HashMap::new(),
                presence: None,
                key_asked: crate::KeyAsked::Asked,
                busy_presence: true,
                devices: Vec::new(),
                new_devices: devices::NewDevices::default(),
                device_sign_out: devices::SignOutBy::default(),
                linking: link_device::Linking::default(),
                phone: None,
                server_page: None,
                directory: Vec::new(),
                seen_presence: HashMap::new(),
            })),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Accept this username and password.
    #[must_use]
    pub fn with_account(self, user_id: &str, password: &str) -> Self {
        self.state().password = Some((user_id.to_owned(), password.to_owned()));
        self
    }

    /// Add a joined room with these timeline items.
    #[must_use]
    pub fn with_room(self, room: RoomSummary, items: Vec<TimelineItem>) -> Self {
        {
            let mut state = self.state();
            state.timelines.insert(room.room_id.clone(), items);
            state.rooms.push(room);
        }
        self
    }

    /// Give `room_id` these joined members.
    #[must_use]
    pub fn with_members(self, room_id: &str, members: Vec<RoomMember>) -> Self {
        self.state().members.insert(room_id.to_owned(), members);
        self
    }

    /// Put these people in the homeserver's user directory.
    #[must_use]
    pub fn with_directory(self, people: Vec<crate::FoundUser>) -> Self {
        self.state().directory = people;
        self
    }

    /// This device knows `people`, best first.
    #[must_use]
    pub fn with_known_people(self, people: Vec<crate::FoundUser>) -> Self {
        self.state().known_people = people;
        self
    }

    /// Those given with [`Self::with_known_people`], and with `fetch` also those given with
    /// [`Self::with_fetched_people`].
    #[must_use]
    pub fn known_people(&self, fetch: bool) -> Vec<crate::FoundUser> {
        let state = self.state();
        let fetched = state.fetched_people.iter().filter(|_| fetch);
        state.known_people.iter().chain(fetched).cloned().collect()
    }

    /// This device knows `people` only once the homeserver is asked who is in the rooms.
    #[must_use]
    pub fn with_fetched_people(self, people: Vec<crate::FoundUser>) -> Self {
        self.state().fetched_people = people;
        self
    }

    /// The first `limit` people of the directory whose name or id contains `term`, any case.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn find_people(
        &self,
        term: &str,
        limit: u32,
    ) -> Result<Vec<crate::FoundUser>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::FindPeople)?;
        Self::signed_in(&state, Operation::FindPeople)?;
        let term = term.to_lowercase();
        let known = |text: &str| text.to_lowercase().contains(&term);
        Ok(state
            .directory
            .iter()
            .filter(|user| {
                known(&user.user_id) || user.display_name.as_deref().is_some_and(known)
            })
            .take(usize::try_from(limit).unwrap_or(usize::MAX))
            .cloned()
            .collect())
    }

    /// Make `user_id` a friend already.
    #[must_use]
    pub fn with_friend(self, user_id: &str) -> Self {
        self.state().friends.insert(user_id.to_owned());
        self
    }

    /// The account's friends.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn friends(&self) -> Result<Vec<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Friends)?;
        Self::signed_in(&state, Operation::Friends)?;
        Ok(state.friends.iter().cloned().collect())
    }

    /// Make `user_id` a friend, or no longer one, and return who is then a friend.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_friend(
        &self,
        user_id: &str,
        friend: bool,
    ) -> Result<Vec<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetFriend)?;
        Self::signed_in(&state, Operation::SetFriend)?;
        if friend {
            state.friends.insert(user_id.to_owned());
        } else {
            state.friends.remove(user_id);
        }
        Ok(state.friends.iter().cloned().collect())
    }

    /// Ignore `user_id` already.
    #[must_use]
    pub fn with_ignored(self, user_id: &str) -> Self {
        self.state().ignored.insert(user_id.to_owned());
        self
    }

    /// The people the account ignores.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn ignored_people(&self) -> Result<Vec<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Ignored)?;
        Self::signed_in(&state, Operation::Ignored)?;
        Ok(state.ignored.iter().cloned().collect())
    }

    /// Ignore `user_id`, or stop ignoring them, and return who is then ignored.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_ignored(
        &self,
        user_id: &str,
        ignored: bool,
    ) -> Result<Vec<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetIgnored)?;
        Self::signed_in(&state, Operation::SetIgnored)?;
        if ignored {
            state.ignored.insert(user_id.to_owned());
        } else {
            state.ignored.remove(user_id);
        }
        Ok(state.ignored.iter().cloned().collect())
    }

    /// Whether every invite is refused already, or `None` for a homeserver that cannot.
    #[must_use]
    pub fn with_invites_blocked(self, blocked: Option<bool>) -> Self {
        self.state().invites_blocked = blocked;
        self
    }

    /// Whether every invite is refused.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn invites_blocked(&self) -> Result<Option<bool>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::InvitesBlocked)?;
        Self::signed_in(&state, Operation::InvitesBlocked)?;
        Ok(state.invites_blocked)
    }

    /// Refuse every invite, or take them again.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn block_invites(&self, block: bool) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::BlockInvites)?;
        Self::signed_in(&state, Operation::BlockInvites)?;
        state.invites_blocked = Some(block);
        Ok(())
    }

    /// Have chosen which pictures show already.
    #[must_use]
    pub fn with_show_media(self, choice: crate::ShowMedia) -> Self {
        self.state().show_media = choice;
        self
    }

    /// Which pictures show without asking.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn show_media(&self) -> Result<crate::ShowMedia, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ShowMedia)?;
        Self::signed_in(&state, Operation::ShowMedia)?;
        Ok(state.show_media)
    }

    /// Choose which pictures show without asking.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_show_media(&self, choice: crate::ShowMedia) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetShowMedia)?;
        Self::signed_in(&state, Operation::SetShowMedia)?;
        state.show_media = choice;
        Ok(())
    }

    /// Give the space `space_id` these rooms, as its server lists them.
    #[must_use]
    pub fn with_space_rooms(self, space_id: &str, rooms: Vec<ListedRoom>) -> Self {
        self.state().space_rooms.insert(space_id.to_owned(), rooms);
        self
    }

    /// Have the space `space_id` hold these.
    pub fn set_space_children(&self, space_id: &str, children: SpaceChildren) {
        self.state()
            .space_children
            .insert(space_id.to_owned(), children);
    }

    /// List `rooms` in the homeserver's directory.
    #[must_use]
    pub fn with_public_rooms(self, rooms: Vec<ListedRoom>) -> Self {
        self.state().public_rooms = rooms;
        self
    }

    /// Put a room this account is not in at `address`, for it to be looked up and joined.
    #[must_use]
    pub fn with_room_elsewhere(self, address: &str, room: FoundRoom) -> Self {
        self.state().elsewhere.insert(address.to_owned(), room);
        self
    }

    /// Make `event_id` the newest message `room_id` notified about, or its newest mention.
    pub fn set_notified(&self, room_id: &str, mention: bool, event_id: &str) {
        self.state()
            .notified
            .insert((room_id.to_owned(), mention), event_id.to_owned());
    }

    /// The message put there with [`Self::set_notified`].
    #[must_use]
    pub fn notified_message(&self, room_id: &str, mention: bool) -> Option<String> {
        self.state()
            .notified
            .get(&(room_id.to_owned(), mention))
            .cloned()
    }

    /// Set `room_id`'s topic, as someone in the room would.
    pub fn set_topic(&self, room_id: &str, topic: &str) {
        let mut state = self.state();
        let State { rooms, topics, .. } = &mut *state;
        topics.insert(room_id.to_owned(), topic.to_owned());
        for room in rooms.iter_mut().filter(|room| room.room_id == room_id) {
            room.topic = Some(topic.to_owned());
        }
    }

    /// Let these join and read `room_id`, which starts as [`NEW_ROOM`].
    pub fn set_access(&self, room_id: &str, access: RoomAccess) {
        self.state().access.insert(room_id.to_owned(), access);
    }

    /// Name `spaces` as those whose members may join `room_id`.
    pub fn set_let_in(&self, room_id: &str, spaces: &[&str]) {
        let spaces = spaces.iter().map(ToString::to_string).collect();
        self.state().let_in.insert(room_id.to_owned(), spaces);
}

    /// Give `room_id` these power levels.
    pub fn set_levels(&self, room_id: &str, levels: RoomLevels) {
        self.state().levels.insert(room_id.to_owned(), levels);
    }

    /// Give `user_id` these profile fields.
    #[must_use]
    pub fn with_profile(
        self,
        user_id: &str,
        fields: serde_json::Map<String, serde_json::Value>,
    ) -> Self {
        self.state().profiles.insert(user_id.to_owned(), fields);
        self
    }

    /// Whether the server has MSC3026 busy presence; it does unless this says otherwise.
    #[must_use]
    pub fn with_busy_presence(self, supported: bool) -> Self {
        self.state().busy_presence = supported;
        self
    }

    /// Give `user_id` this presence, as their server would report it.
    pub fn set_seen_presence(&self, user_id: &str, presence: crate::SeenPresence) {
        self.state()
            .seen_presence
            .insert(user_id.to_owned(), presence);
    }

    /// `user_id`'s presence: what [`Self::set_seen_presence`] gave them, else offline.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] without a session, or a failure scripted for
    /// [`Operation::Presence`].
    #[allow(clippy::unused_async, reason = "async to match the real client's call")]
    pub async fn fetch_presence(&self, user_id: &str) -> Result<crate::SeenPresence, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Presence)?;
        Self::signed_in(&state, Operation::Presence)?;
        Ok(state
            .seen_presence
            .get(user_id)
            .copied()
            .unwrap_or(crate::SeenPresence::Offline))
    }

    /// The presence last set for the signed-in user; `None` until one is set.
    #[must_use]
    pub fn own_presence(&self) -> Option<crate::OwnPresence> {
        self.state().presence
    }

    /// Give `room_id` these items, oldest first, before its timeline, for paging back to find.
    #[must_use]
    pub fn with_history(self, room_id: &str, items: Vec<TimelineItem>) -> Self {
        self.state().history.insert(room_id.to_owned(), items);
        self
    }

    /// Accept this recovery key; `recover` with any other text fails.
    #[must_use]
    pub fn with_recovery_key(self, key: &str) -> Self {
        self.state().recovery_key = Some(key.to_owned());
        self
    }

    /// Make the next call of `operation` fail with `message`.
    pub fn fail_next(&self, operation: Operation, message: &str) {
        self.script(operation, message, Some(1));
    }

    /// Make every call of `operation` fail with `message` until [`Self::clear_failures`].
    pub fn fail_always(&self, operation: Operation, message: &str) {
        self.script(operation, message, None);
    }

    pub fn clear_failures(&self) {
        self.state().failures.clear();
    }

    fn script(&self, operation: Operation, message: &str, remaining: Option<u32>) {
        self.state().failures.insert(
            operation,
            Failure {
                message: message.to_owned(),
                remaining,
            },
        );
    }

    pub fn set_encryption_status(&self, status: EncryptionStatus) {
        self.state().status = status;
    }

    /// Say whether the account's own identity vouches for this session.
    pub fn set_session_verified(&self, verified: bool) {
        self.state().session_verified = Some(verified);
    }

    /// Whether it does; `None` while that is not known.
    #[must_use]
    pub fn session_verified(&self) -> Option<bool> {
        self.state().session_verified
    }

    pub fn set_verification_state(&self, verification: VerificationState) {
        self.state().verification = verification;
    }

    /// Store `bytes` as the file at `mxc`, for [`Self::fetch_media`].
    pub fn set_media(&self, mxc: &str, bytes: Vec<u8>) {
        self.state().media.insert(mxc.to_owned(), bytes);
    }

    /// Say that `url` leads to `page`, for [`Self::link_preview`].
    pub fn set_page(&self, url: &str, page: LinkedPage) {
        self.state().pages.insert(url.to_owned(), page);
    }

    /// The page set for `url`, which `room_id` links to. An encrypted room is refused unless
    /// `even_encrypted`.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::LinkPreview`], and [`FakeError::UnknownRoom`] for
    /// a refused room.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn link_preview(
        &self,
        room_id: &str,
        url: &str,
        even_encrypted: bool,
    ) -> Result<Option<LinkedPage>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::LinkPreview)?;
        Self::signed_in(&state, Operation::LinkPreview)?;
        let mut rooms = state.rooms.iter();
        if !rooms.any(|room| room.room_id == room_id && (even_encrypted || !room.encrypted)) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        Ok(state.pages.get(url).cloned())
    }

    /// The stored file behind `media`. The fake has no thumbnails: every size is the file.
    ///
    /// # Errors
    /// A scripted failure, [`FakeError::SignedOut`], or [`FakeError::UnknownMedia`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn fetch_media(&self, media: &Media, size: MediaSize) -> Result<Vec<u8>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::FetchMedia)?;
        Self::signed_in(&state, Operation::FetchMedia)?;
        // The sender's own small picture where a test gave it, as a server would.
        let whole = matches!(size, MediaSize::Full | MediaSize::UpTo { .. });
        let small = media.thumbnail_key().filter(|_| !whole);
        small
            .and_then(|small| state.media.get(small))
            .or_else(|| state.media.get(media.key()))
            .cloned()
            .ok_or_else(|| FakeError::UnknownMedia {
                key: media.key().to_owned(),
            })
    }

    /// Every watched download stops halfway from now on, or goes on to its end again.
    pub fn stop_downloads_halfway(&self, stop: bool) {
        self.state().downloads_stop = stop;
    }

    /// [`Self::fetch_media`] for the whole file, telling `watch` at half of it and at its end.
    ///
    /// # Errors
    /// As [`Self::fetch_media`].
    pub async fn fetch_media_watched(
        &self,
        media: &Media,
        watch: crate::FetchWatch,
    ) -> Result<Vec<u8>, FakeError> {
        let bytes = self.fetch_media(media, MediaSize::Full).await?;
        let total = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        watch(total / 2, Some(total));
        let stop = self.state().downloads_stop;
        if stop {
            std::future::pending::<()>().await;
        }
        watch(total, Some(total));
        Ok(bytes)
    }

    fn check(state: &mut State, operation: Operation) -> Result<(), FakeError> {
        let Some(failure) = state.failures.get_mut(&operation) else {
            return Ok(());
        };
        let message = failure.message.clone();
        match &mut failure.remaining {
            Some(1) => {
                state.failures.remove(&operation);
            }
            Some(left) => *left = left.saturating_sub(1),
            None => {}
        }
        Err(FakeError::Scripted { operation, message })
    }

    fn signed_in(state: &State, operation: Operation) -> Result<&FakeSession, FakeError> {
        state
            .session
            .as_ref()
            .ok_or(FakeError::SignedOut { operation })
    }

    fn start_session(state: &mut State, user_id: &str, auth_kind: AuthKind) -> FakeSession {
        let session = FakeSession {
            user_id: user_id.to_owned(),
            auth_kind,
            session_id: CorrelationId::new(),
        };
        state.session = Some(session.clone());
        state.saved = Some(session.clone());
        session
    }

    /// # Errors
    /// [`FakeError::Rejected`] unless the pair matches [`Self::with_account`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn sign_in_with_password(
        &self,
        username: &str,
        password: &str,
    ) -> Result<FakeSession, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SignInPassword)?;
        let accepted = state
            .password
            .as_ref()
            .is_some_and(|(user, pw)| user == username && pw == password);
        if !accepted {
            return Err(FakeError::Rejected);
        }
        Ok(Self::start_session(
            &mut state,
            username,
            AuthKind::Password,
        ))
    }

    /// The OIDC entry point: the fake signs in at once, as if the browser step succeeded.
    ///
    /// # Errors
    /// [`FakeError::Scripted`] when scripted to fail.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn sign_in_with_oauth(&self) -> Result<FakeSession, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SignInOauth)?;
        let user = state.oauth_user.clone();
        Ok(Self::start_session(&mut state, &user, AuthKind::Oidc))
    }

    /// Restore the last signed-in session without a password.
    ///
    /// # Errors
    /// [`FakeError::NothingToRestore`] after sign-out or before any sign-in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn restore(&self) -> Result<FakeSession, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Restore)?;
        let saved = state.saved.clone().ok_or(FakeError::NothingToRestore)?;
        let session = FakeSession {
            session_id: CorrelationId::new(),
            ..saved
        };
        state.session = Some(session.clone());
        Ok(session)
    }

    /// End the session and forget the saved one. A scripted failure still ends both, as the
    /// real sign-out does: its server logout is best effort and its local steps always run.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; the scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn sign_out(&self) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::signed_in(&state, Operation::SignOut)?;
        let scripted = Self::check(&mut state, Operation::SignOut);
        state.session = None;
        state.saved = None;
        state.kept_drafts = None;
        state.kept_scheduled = None;
        scripted
    }

    /// What [`Self::keep_drafts`] last kept.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    pub fn kept_drafts(&self) -> Result<Option<String>, FakeError> {
        let state = self.state();
        Self::signed_in(&state, Operation::KeepDrafts)?;
        Ok(state.kept_drafts.clone())
    }

    /// Keep `drafts` until the account signs out.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in, and the failure set with
    /// [`Self::fail_next`].
    pub fn keep_drafts(&self, drafts: Option<String>) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::KeepDrafts)?;
        Self::signed_in(&state, Operation::KeepDrafts)?;
        state.kept_drafts = drafts;
        drop(state);
        Ok(())
    }

    /// What [`Self::keep_scheduled`] last kept.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    pub fn kept_scheduled(&self) -> Result<Option<String>, FakeError> {
        let state = self.state();
        Self::signed_in(&state, Operation::KeepScheduled)?;
        Ok(state.kept_scheduled.clone())
    }

    /// Keep `messages` until the account signs out.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in, and the failure set with
    /// [`Self::fail_next`].
    pub fn keep_scheduled(&self, messages: Option<String>) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::KeepScheduled)?;
        Self::signed_in(&state, Operation::KeepScheduled)?;
        state.kept_scheduled = messages;
        drop(state);
        Ok(())
    }

    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn room_list(&self) -> Result<Vec<RoomSummary>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RoomList)?;
        Self::signed_in(&state, Operation::RoomList)?;
        Ok(state.rooms.clone())
    }

    /// The joined members of `room_id`: those given with [`Self::with_members`], none otherwise.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn members(&self, room_id: &str) -> Result<Vec<RoomMember>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Members)?;
        Self::signed_in(&state, Operation::Members)?;
        if !state.timelines.contains_key(room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        Ok(state.members.get(room_id).cloned().unwrap_or_default())
    }

    /// What `room_id`'s panel shows: the room as added, its topic from [`Self::set_topic`], and
    /// the members given with [`Self::with_members`], counted.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn room_details(&self, room_id: &str) -> Result<RoomDetails, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RoomDetails)?;
        Self::signed_in(&state, Operation::RoomDetails)?;
        let room = state
            .rooms
            .iter()
            .find(|room| room.room_id == room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let bots = state.bots.get(room_id);
        let is_bot = |member: &&RoomMember| bots.is_some_and(|ids| ids.contains(&member.user_id));
        let members = state.members.get(room_id).map_or(&[][..], Vec::as_slice);
        let bots = members.iter().filter(is_bot).count();
        let people = members.len().saturating_sub(bots);
        Ok(RoomDetails {
            name: room.display_name.clone(),
            topic: state.topics.get(room_id).cloned(),
            avatar: room.avatar.clone(),
            encrypted: Some(room.encrypted),
            access: state.access.get(room_id).copied().unwrap_or(NEW_ROOM),
            let_in: state.let_in.get(room_id).cloned().unwrap_or_default(),
            levels: state
                .levels
                .get(room_id)
                .cloned()
                .unwrap_or_else(|| new_levels(room.powers.edit_room)),
            people: u64::try_from(people).unwrap_or(u64::MAX),
            bots: u64::try_from(bots).unwrap_or(u64::MAX),
            direct: room.kind == RoomKind::Direct,
            notify: RoomNotify {
                chosen: state.room_notify.get(room_id).copied(),
                usual: NotifyMode::All,
            },
            requests: state.asking.get(room_id).cloned().unwrap_or_default(),
            may_refuse: room.powers.moderate,
            may_invite: !state.no_invites.iter().any(|id| id == room_id),
            may: RoomEditPowers {
                name: room.powers.edit_room,
                topic: room.powers.edit_room,
                picture: room.powers.edit_room,
                joins: room.powers.edit_room,
                reads: room.powers.edit_room,
                rules: room.powers.edit_room,
                addresses: room.powers.edit_room,
                keeps: room.powers.edit_room,
            },
        })
    }

    /// Make `room_id` notify as `choice`, or as the default for `None`.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_room_notify(
        &self,
        room_id: &str,
        choice: Option<NotifyMode>,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetRoomNotify)?;
        Self::signed_in(&state, Operation::SetRoomNotify)?;
        if !state.rooms.iter().any(|room| room.room_id == room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        match choice {
            Some(mode) => state.room_notify.insert(room_id.to_owned(), mode),
            None => state.room_notify.remove(room_id),
        };
        Ok(())
    }

    /// Pin `events` in `room_id`, the oldest pin first.
    #[must_use]
    pub fn with_pinned(self, room_id: &str, events: &[&str]) -> Self {
        let events = events.iter().map(|event| (*event).to_owned()).collect();
        self.state().pinned.insert(room_id.to_owned(), events);
        self
    }

    /// The messages pinned in `room_id`, newest pin first. One that is not in its timeline or
    /// its history cannot be read. The account may pin where it may edit the room.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn pins(&self, room_id: &str) -> Result<Pins, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Pins)?;
        Self::signed_in(&state, Operation::Pins)?;
        let room = state
            .rooms
            .iter()
            .find(|room| room.room_id == room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let pinned = state.pinned.get(room_id).into_iter().flatten().rev();
        let messages = pinned.map(|event_id| PinnedMessage {
            event_id: event_id.clone(),
            said: said_in(&state, room_id, event_id),
        });
        Ok(Pins {
            messages: messages.collect(),
            may_pin: room.powers.edit_room,
        })
    }

    /// The picture or file that came with the message `event_id` of `room_id`.
    #[must_use]
    pub fn file_of(&self, room_id: &str, event_id: &str) -> Option<SentFile> {
        let state = self.state();
        [&state.history, &state.timelines]
            .into_iter()
            .filter_map(|items| items.get(room_id))
            .flatten()
            .filter_map(file_in)
            .find(|file| file.event_id == event_id)
    }

    /// Ten of the pictures and files of `room_id`, going back from `from`.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::RoomFiles`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn room_files(
        &self,
        room_id: &str,
        from: Option<String>,
    ) -> Result<RoomFilesPart, FakeError> {
        const PART: usize = 10;
        let mut state = self.state();
        Self::check(&mut state, Operation::RoomFiles)?;
        Self::signed_in(&state, Operation::RoomFiles)?;
        let known = [&state.history, &state.timelines]
            .into_iter()
            .filter_map(|items| items.get(room_id))
            .flatten();
        let mut sent: Vec<SentFile> = known.filter_map(file_in).collect();
        drop(state);
        sent.reverse();
        let from = from.and_then(|from| from.parse().ok()).unwrap_or(0_usize);
        let end = from.saturating_add(PART);
        Ok(RoomFilesPart {
            next: (end < sent.len()).then(|| end.to_string()),
            files: sent.into_iter().skip(from).take(PART).collect(),
        })
    }

    /// Ten of the messages of `room_id`, going back from `from`. The fake keeps no edits.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::ChatHistory`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn chat_history(
        &self,
        room_id: &str,
        from: Option<String>,
    ) -> Result<ChatPart, FakeError> {
        const PART: usize = 10;
        let mut state = self.state();
        Self::check(&mut state, Operation::ChatHistory)?;
        Self::signed_in(&state, Operation::ChatHistory)?;
        let mut events: Vec<ChatEvent> = [&state.history, &state.timelines]
            .into_iter()
            .filter_map(|items| items.get(room_id))
            .flatten()
            .filter_map(|item| match &item.body {
                ItemBody::Event(event) => Some(ChatEvent {
                    event_id: remote_id(event)?.to_owned(),
                    sender: event.sender.clone(),
                    timestamp_ms: event.timestamp_ms,
                    decryption: event.decryption.clone(),
                    said: match event.decryption {
                        Decryption::UnableToDecrypt { .. } => Said::Unreadable,
                        _ => Said::Message(event.content.clone()),
                    },
                }),
                _ => None,
            })
            .collect();
        drop(state);
        events.reverse();
        let from = from.and_then(|from| from.parse().ok()).unwrap_or(0_usize);
        let end = from.saturating_add(PART);
        let next = (end < events.len()).then(|| end.to_string());
        let events: Vec<_> = events.into_iter().skip(from).take(PART).collect();
        Ok(ChatPart {
            latest_ms: events.iter().map(|event| event.timestamp_ms).max(),
            events,
            next,
        })
    }

    /// Pin `event_id` in `room_id`, or unpin it.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::SetPinned`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_pinned(
        &self,
        room_id: &str,
        event_id: &str,
        pinned: bool,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetPinned)?;
        Self::signed_in(&state, Operation::SetPinned)?;
        let pins = state.pinned.entry(room_id.to_owned()).or_default();
        pins.retain(|pin| pin != event_id);
        if pinned {
            pins.push(event_id.to_owned());
        }
        drop(state);
        Ok(())
    }

    /// The messages saved for later, the newest first.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Saved`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn saved_messages(&self) -> Result<Vec<crate::SavedMessage>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Saved)?;
        Self::signed_in(&state, Operation::Saved)?;
        let newest_first = state.saved_later.iter().rev();
        Ok(newest_first
            .map(|id| crate::SavedMessage {
                id: id.clone(),
                room_name: state
                    .rooms
                    .iter()
                    .find(|room| room.room_id == id.room_id)
                    .map(|room| room.display_name.clone()),
                said: said_in(&state, &id.room_id, &id.event_id),
            })
            .collect())
    }

    /// Which messages are saved for later, the newest first.
    ///
    /// # Errors
    /// As for [`Self::saved_messages`].
    pub async fn saved_refs(&self) -> Result<Vec<crate::SavedRef>, FakeError> {
        let messages = self.saved_messages().await?;
        Ok(messages.into_iter().map(|message| message.id).collect())
    }

    /// Save a message for later, or take it off the list; returns what is then saved.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::SetSaved`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_saved(
        &self,
        id: &crate::SavedRef,
        saved: bool,
    ) -> Result<Vec<crate::SavedRef>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetSaved)?;
        Self::signed_in(&state, Operation::SetSaved)?;
        state.saved_later.retain(|kept| kept != id);
        if saved {
            state.saved_later.push(id.clone());
        } else {
            state.reminders.retain(|reminder| reminder.id != *id);
        }
        Ok(state.saved_later.iter().rev().cloned().collect())
    }

    /// The account's notification rules on the server.
    #[must_use]
    pub fn account_notify(&self) -> AccountNotify {
        self.state().account_notify.clone()
    }

    /// Make `change` to the account's notification rules.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::ChangeAccountNotify`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn change_account_notify(&self, change: NotifyChange) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ChangeAccountNotify)?;
        Self::signed_in(&state, Operation::ChangeAccountNotify)?;
        state.account_notify.apply(&change);
        Ok(())
    }

    /// Take the power to invite people to `room_id` from the account.
    #[must_use]
    pub fn without_inviting(self, room_id: &str) -> Self {
        self.state().no_invites.push(room_id.to_owned());
        self
    }

    /// Who was invited with [`Self::invite_user`], as (room id, user id), oldest first.
    #[must_use]
    pub fn invited(&self) -> Vec<(String, String)> {
        let state = self.state();
        let invited = state.invited.iter();
        invited.map(|(room, user, _)| (room.clone(), user.clone())).collect()
    }

    /// What went with each invite sent with [`Self::invite_user`], oldest first.
    #[must_use]
    pub fn invite_messages(&self) -> Vec<Option<String>> {
        let state = self.state();
        state.invited.iter().map(|(.., message)| message.clone()).collect()
    }

    /// Have `user_id` be invited to `room_id`, by nobody in particular.
    pub fn set_invited(&self, room_id: &str, user_id: &str) {
        let invite = (room_id.to_owned(), user_id.to_owned(), None);
        self.state().invited.push(invite);
    }

    /// Invite `user_id` to `room_id`, unless they are one of its members or were invited.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::InviteUser`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn invite_user(
        &self,
        room_id: &str,
        user_id: &str,
        message: Option<&str>,
    ) -> Result<Invited, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::InviteUser)?;
        Self::signed_in(&state, Operation::InviteUser)?;
        let invited = state
            .invited
            .iter()
            .any(|(room, user, _)| room == room_id && user == user_id);
        let joined = state
            .members
            .get(room_id)
            .is_some_and(|members| members.iter().any(|member| member.user_id == user_id));
        if joined || invited {
            return Ok(Invited::AlreadyThere);
        }
        if let Some(asking) = state.asking.get_mut(room_id) {
            asking.retain(|person| person.user_id != user_id);
        }
        state.invited.push((
            room_id.to_owned(),
            user_id.to_owned(),
            message.map(str::to_owned),
        ));
        Ok(Invited::Sent)
    }

    /// Name the members of `room_id` that are bots which keep it going.
    #[must_use]
    pub fn with_bots(self, room_id: &str, bots: Vec<String>) -> Self {
        self.state().bots.insert(room_id.to_owned(), bots);
        self
    }

    /// The bots named with [`Self::with_bots`].
    #[must_use]
    pub fn bots(&self, room_id: &str) -> Vec<String> {
        self.state().bots.get(room_id).cloned().unwrap_or_default()
    }

    /// Have these people ask to join `room_id`.
    pub fn set_asking(&self, room_id: &str, people: Vec<JoinRequest>) {
        self.state().asking.insert(room_id.to_owned(), people);
    }

    /// Ban these people from `room_id`.
    #[must_use]
    pub fn with_banned(self, room_id: &str, banned: Vec<RoomMember>) -> Self {
        self.state().banned.insert(room_id.to_owned(), banned);
        self
    }

    /// What was done with [`Self::moderate`], as (room id, user id, what), oldest first.
    #[must_use]
    pub fn moderated(&self) -> Vec<(String, String, Moderation)> {
        self.state().moderated.clone()
    }

    /// Whether `user_id` may remove the account from the room `room_id`, by the levels of its
    /// members.
    #[must_use]
    pub fn may_be_removed_by(&self, room_id: &str, user_id: &str) -> bool {
        let state = self.state();
        let own = state.session.as_ref().map(|session| session.user_id.clone());
        let level = |user: &str| {
            let people = state.members.get(room_id)?;
            let found = people.iter().find(|member| member.user_id == user)?;
            Some(found.power_level)
        };
        let theirs = level(user_id).unwrap_or(0);
        theirs >= 50 && theirs > own.and_then(|own| level(&own)).unwrap_or(0)
    }

    /// `user_id`'s place in `room_id`: their level is the one [`Self::with_members`] gave them,
    /// and a room takes level 50 to remove or ban and 100 to change a level, as rooms start out.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn member_powers(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<MemberPowers, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::MemberPowers)?;
        let own = Self::signed_in(&state, Operation::MemberPowers)?
            .user_id
            .clone();
        if !state.timelines.contains_key(room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        let find = |people: &HashMap<String, Vec<RoomMember>>, user: &str| {
            let people = people.get(room_id)?;
            let found = people.iter().find(|member| member.user_id == user)?;
            Some(found.power_level)
        };
        let joined = find(&state.members, user_id);
        let banned = find(&state.banned, user_id);
        let invited = state
            .invited
            .iter()
            .any(|(room, user, _)| room == room_id && user == user_id);
        let own_level = find(&state.members, &own).unwrap_or(0);
        let level = joined.or(banned).unwrap_or(0);
        let moderates = own_level >= 50 && level < own_level;
        Ok(MemberPowers {
            standing: if joined.is_some() {
                Standing::Joined
            } else if banned.is_some() {
                Standing::Banned
            } else if invited {
                Standing::Invited
            } else {
                Standing::Away
            },
            level,
            own_level,
            default_level: 0,
            may_remove: moderates,
            may_ban: moderates,
            may_unban: moderates,
            may_change_level: own_level >= 100 && (level < own_level || own == user_id),
        })
    }

    /// The people invited to `room_id` who have not joined.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::InvitedPeople`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn invited_members(&self, room_id: &str) -> Result<Vec<RoomMember>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::InvitedPeople)?;
        Self::signed_in(&state, Operation::InvitedPeople)?;
        let invited = state.invited.iter().filter(|(room, ..)| room == room_id);
        Ok(invited
            .map(|(_, user_id, _)| RoomMember {
                user_id: user_id.clone(),
                display_name: None,
                avatar: None,
                power_level: 0,
            })
            .collect())
    }

    /// The people banned from `room_id`.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Banned`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn banned(&self, room_id: &str) -> Result<Vec<RoomMember>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Banned)?;
        Self::signed_in(&state, Operation::Banned)?;
        Ok(state.banned.get(room_id).cloned().unwrap_or_default())
    }

    /// Do `moderation` to `user_id` in `room_id`. Someone who is not a member of it is left as
    /// they are.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Moderate`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn moderate(
        &self,
        room_id: &str,
        user_id: &str,
        moderation: Moderation,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Moderate)?;
        Self::signed_in(&state, Operation::Moderate)?;
        state
            .moderated
            .push((room_id.to_owned(), user_id.to_owned(), moderation.clone()));
        match moderation {
            Moderation::TimeOut { until } => {
                timeouts::start(&mut state, room_id, user_id, until);
                return Ok(());
            }
            Moderation::EndTimeout => {
                timeouts::end(&mut state, room_id, user_id);
                return Ok(());
            }
            _ => {}
        }
        let State {
            asking,
            invited,
            members,
            banned,
            ..
        } = &mut *state;
        let members = members.entry(room_id.to_owned()).or_default();
        let banned = banned.entry(room_id.to_owned()).or_default();
        let at = members.iter().position(|member| member.user_id == user_id);
        match moderation {
            Moderation::Remove { .. } => {
                at.map(|at| members.remove(at));
                invited.retain(|(room, user, _)| room != room_id || user != user_id);
                if let Some(asking) = asking.get_mut(room_id) {
                    asking.retain(|person| person.user_id != user_id);
                }
            }
            Moderation::Ban { .. } => banned.extend(at.map(|at| members.remove(at))),
            Moderation::Unban => banned.retain(|member| member.user_id != user_id),
            Moderation::SetLevel(level) => {
                if let Some(member) = at.and_then(|at| members.get_mut(at)) {
                    member.power_level = level;
                }
            }
            Moderation::TimeOut { .. } | Moderation::EndTimeout => {}
        }
        Ok(())
    }

    /// Make `edit` to `room_id`. A picture gets a made-up address.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn edit_room(&self, room_id: &str, edit: RoomEdit) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::EditRoom)?;
        Self::signed_in(&state, Operation::EditRoom)?;
        let State {
            access,
            let_in,
            levels,
            rooms,
            topics,
            uploads,
            ..
        } = &mut *state;
        let room = rooms
            .iter_mut()
            .find(|room| room.room_id == room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        match edit {
            RoomEdit::Name(name) => room.display_name = name,
            RoomEdit::Topic(topic) if topic.is_empty() => {
                topics.remove(room_id);
                room.topic = None;
            }
            RoomEdit::Topic(topic) => {
                room.topic = Some(topic.clone());
                topics.insert(room_id.to_owned(), topic);
            }
            RoomEdit::Picture(bytes) => {
                uploads.push(bytes);
                let url = "mxc://fake.invalid/room-picture".into();
                room.avatar = Some(Media::new(MediaSource::Plain(url), None));
            }
            RoomEdit::NoPicture => room.avatar = None,
            RoomEdit::Joins(choice) => {
                let access = access.entry(room_id.to_owned()).or_insert(NEW_ROOM);
                access.joins = WhoJoins::Chosen(choice);
                let_in.remove(room_id);
            }
            RoomEdit::JoinsFrom(spaces) => {
                let access = access.entry(room_id.to_owned()).or_insert(NEW_ROOM);
                access.joins = if spaces.is_empty() {
                    WhoJoins::Chosen(JoinChoice::Invited)
                } else {
                    WhoJoins::SpaceMembers
                };
                let_in.insert(room_id.to_owned(), spaces);
            }
            RoomEdit::Reads(who) => {
                let access = access.entry(room_id.to_owned()).or_insert(NEW_ROOM);
                access.reads = Some(who);
            }
            RoomEdit::Keeps(keep) => {
                let access = access.entry(room_id.to_owned()).or_insert(NEW_ROOM);
                access.keeps = Some(Keeping {
                    asked: keep.age(),
                    real: keep.age(),
                });
            }
            RoomEdit::Needs(action, level) => {
                let levels = levels
                    .entry(room_id.to_owned())
                    .or_insert_with(|| new_levels(room.powers.edit_room));
                for needed in &mut levels.needed {
                    if needed.0 == action {
                        needed.1 = level;
                    }
                }
            }
        }
        Ok(())
    }

    /// The addresses of `room_id`: none, until some are added.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added; [`FakeError::SignedOut`] when
    /// nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn room_addresses(&self, room_id: &str) -> Result<RoomAddresses, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RoomAddresses)?;
        Self::signed_in(&state, Operation::RoomAddresses)?;
        if !state.rooms.iter().any(|room| room.room_id == room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        Ok(state
            .addresses
            .rooms
            .get(room_id)
            .cloned()
            .unwrap_or_else(no_addresses))
    }

    /// The homeserver refuses to list rooms in its directory from now on.
    pub fn list_no_rooms(&self) {
        self.state().addresses.lists_none = true;
    }

    /// Make `edit` to the addresses of `room_id`. An address any room has is taken.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added; [`FakeError::SignedOut`] when
    /// nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn change_addresses(
        &self,
        room_id: &str,
        edit: AddressEdit,
    ) -> Result<AddressChange, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ChangeAddresses)?;
        Self::signed_in(&state, Operation::ChangeAddresses)?;
        if !state.rooms.iter().any(|room| room.room_id == room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        let taken = |address: &String| {
            state
                .addresses
                .rooms
                .values()
                .any(|room| room.main.as_ref() == Some(address) || room.others.contains(address))
        };
        if matches!(&edit, AddressEdit::Add(address) if taken(address)) {
            return Ok(AddressChange::Taken);
        }
        if matches!(edit, AddressEdit::List(true)) && state.addresses.lists_none {
            return Ok(AddressChange::Refused);
        }
        let now = state
            .addresses
            .rooms
            .entry(room_id.to_owned())
            .or_insert_with(no_addresses);
        match edit {
            AddressEdit::Add(address) if now.main.is_none() => now.main = Some(address),
            AddressEdit::Add(address) => now.others.push(address),
            AddressEdit::Remove(address) => {
                now.main = now.main.take().filter(|main| *main != address);
                now.others.retain(|other| *other != address);
            }
            AddressEdit::MakeMain(address) => {
                now.others.retain(|other| *other != address);
                now.others.extend(now.main.replace(address));
            }
            AddressEdit::List(listed) => now.listed = listed,
        }
        now.others.sort();
        Ok(AddressChange::Made)
    }

    /// Every field of `user_id`'s profile, as given with [`Self::with_profile`].
    ///
    /// # Errors
    /// [`FakeError::UnknownUser`] for a user with no profile, as a server answers 404;
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn profile(
        &self,
        user_id: &str,
    ) -> Result<serde_json::Map<String, serde_json::Value>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Profile)?;
        Self::signed_in(&state, Operation::Profile)?;
        state
            .profiles
            .get(user_id)
            .cloned()
            .ok_or_else(|| FakeError::UnknownUser {
                user_id: user_id.to_owned(),
            })
    }

    /// Set the signed-in user's own profile field `key` to `value`, or remove it for `None`.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] without a session, or a failure scripted for
    /// [`Operation::SaveProfile`].
    #[allow(clippy::unused_async, reason = "async to match the real client's call")]
    pub async fn save_own_profile_field(
        &self,
        key: &str,
        value: Option<serde_json::Value>,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SaveProfile)?;
        let user_id = Self::signed_in(&state, Operation::SaveProfile)?
            .user_id
            .clone();
        let fields = state.profiles.entry(user_id).or_default();
        match value {
            Some(value) => {
                fields.insert(key.to_owned(), value);
            }
            None => {
                fields.remove(key);
            }
        }
        Ok(())
    }

    /// Set the signed-in user's presence, as the real client does: busy falls back to online
    /// on a server without MSC3026. Returns what was set.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] without a session, or a failure scripted for
    /// [`Operation::SetPresence`].
    #[allow(clippy::unused_async, reason = "async to match the real client's call")]
    pub async fn set_own_presence(
        &self,
        wanted: crate::OwnPresence,
    ) -> Result<crate::OwnPresence, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetPresence)?;
        Self::signed_in(&state, Operation::SetPresence)?;
        let sent = crate::presence_to_send(wanted, state.busy_presence);
        state.presence = Some(sent);
        Ok(sent)
    }

    /// The rooms, in the order they were added, whose members given with
    /// [`Self::with_members`] include `user_id`.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn mutual_rooms(&self, user_id: &str) -> Result<Vec<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::MutualRooms)?;
        Self::signed_in(&state, Operation::MutualRooms)?;
        Ok(state.rooms_with(user_id))
    }

    /// The name `user_id` has in `room_id`: their `display_name` among the members given with
    /// [`Self::with_members`], `None` otherwise.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn room_name_of(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RoomName)?;
        Self::signed_in(&state, Operation::RoomName)?;
        Ok(state
            .members
            .get(room_id)
            .and_then(|members| members.iter().find(|member| member.user_id == user_id))
            .and_then(|member| member.display_name.clone()))
    }

    /// The items of `room_id`'s timeline, oldest first. Thread replies are left out, as the
    /// real room timeline does; their roots count them.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn open_timeline(&self, room_id: &str) -> Result<Vec<TimelineItem>, FakeError> {
        self.open_timeline_with(room_id, crate::Replies::default()).await
    }

    /// [`Self::open_timeline`], with the replies in threads where `replies` says.
    ///
    /// # Errors
    /// As [`Self::open_timeline`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn open_timeline_with(
        &self,
        room_id: &str,
        replies: crate::Replies,
    ) -> Result<Vec<TimelineItem>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::OpenTimeline)?;
        Self::signed_in(&state, Operation::OpenTimeline)?;
        let items = state
            .timelines
            .get(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        Ok(items
            .iter()
            .filter(
                |item| {
                    replies == crate::Replies::InTheRoomToo
                        || !matches!(&item.body, ItemBody::Event(event) if event.thread_root.is_some())
                },
            )
            .cloned()
            .collect())
    }

    /// Move up to `count` of the newest items still hidden before `room_id`'s timeline onto
    /// its front, as the real timeline does when it paginates backwards.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn paginate_back(&self, room_id: &str, count: u16) -> Result<OlderPage, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::PaginateBack)?;
        Self::signed_in(&state, Operation::PaginateBack)?;
        if !state.timelines.contains_key(room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        let hidden = state.history.entry(room_id.to_owned()).or_default();
        let keep = hidden.len().saturating_sub(usize::from(count));
        let items = hidden.split_off(keep);
        let reached_start = hidden.is_empty();
        if let Some(timeline) = state.timelines.get_mut(room_id) {
            timeline.splice(0..0, items.iter().cloned());
        }
        Ok(OlderPage {
            items,
            reached_start,
        })
    }

    /// The id of the first message of `room_id` at `unix_ms` or after it, or else the last before
    /// it, among all it has.
    ///
    /// # Errors
    /// The failure set with [`Self::fail_next`]; [`FakeError::UnknownRoom`] for a room without
    /// messages.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn event_near(&self, room_id: &str, unix_ms: u64) -> Result<String, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::EventNear)?;
        let hidden = state.history.get(room_id).into_iter().flatten();
        let shown = state.timelines.get(room_id).into_iter().flatten();
        let mut last = None;
        for item in hidden.chain(shown) {
            let ItemBody::Event(event) = &item.body else {
                continue;
            };
            let EventRef::Remote { event_id } = &event.event_ref else {
                continue;
            };
            last = Some(event_id);
            if event.timestamp_ms >= unix_ms {
                break;
            }
        }
        last.cloned().ok_or_else(|| FakeError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
    }

    /// Every item of `room_id`'s timeline, those paging back has not revealed too, oldest first,
    /// and the root of the thread `event_id` replies in: what a timeline opened around that event
    /// is a part of.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added, [`FakeError::UnknownEvent`] for
    /// an event it does not have.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn event_context(
        &self,
        room_id: &str,
        event_id: &str,
    ) -> Result<(Vec<TimelineItem>, Option<String>), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::EventContext)?;
        Self::signed_in(&state, Operation::EventContext)?;
        let shown = state
            .timelines
            .get(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let hidden = state.history.get(room_id).into_iter().flatten();
        let all = hidden.chain(shown);
        let thread_root = all
            .clone()
            .find_map(|item| match &item.body {
                ItemBody::Event(event) => {
                    matches!(&event.event_ref, EventRef::Remote { event_id: id } if id == event_id)
                        .then(|| event.thread_root.clone())
                }
                _ => None,
            })
            .ok_or_else(|| FakeError::UnknownEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            })?;
        let in_room = |item: &&TimelineItem| {
            !matches!(&item.body, ItemBody::Event(event) if event.thread_root.is_some())
        };
        Ok((all.filter(in_room).cloned().collect(), thread_root))
    }

    /// Fails as [`Operation::PaginateForward`] was scripted to; the port keeps which items a
    /// timeline opened around an event shows.
    ///
    /// # Errors
    /// The scripted failure.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn paginate_forward(&self) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::PaginateForward)
    }

    /// Append a text message from the signed-in user, already `Sent`.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn send_message(&self, room_id: &str, body: &str) -> Result<(), FakeError> {
        self.append_own_text(room_id, body, None, None)
    }

    /// The thread of `room_id` that starts at the event `root`: the root, then its replies,
    /// oldest first.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn open_thread(
        &self,
        room_id: &str,
        root: &str,
    ) -> Result<Vec<TimelineItem>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::OpenTimeline)?;
        Self::signed_in(&state, Operation::OpenTimeline)?;
        let items = state
            .timelines
            .get(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        Ok(items
            .iter()
            .filter(|item| match &item.body {
                ItemBody::Event(event) => {
                    remote_id(event) == Some(root) || event.thread_root.as_deref() == Some(root)
                }
                _ => false,
            })
            .cloned()
            .collect())
    }

    /// The threads in the timeline of `room_id`, or with `mine` those this account took part
    /// in, two to a page, the one with the newest reply first.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn threads(
        &self,
        room_id: &str,
        mine: bool,
        from: Option<String>,
    ) -> Result<ThreadsPage, FakeError> {
        const PAGE: usize = 2;
        let mut state = self.state();
        Self::check(&mut state, Operation::Threads)?;
        let me = Self::signed_in(&state, Operation::Threads)?.user_id.clone();
        let items = state
            .timelines
            .get(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let mut found: Vec<(usize, bool, RoomThread)> = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let ItemBody::Event(event) = &item.body else {
                continue;
            };
            let own = event.sender.user_id == me;
            if let Some(root) = &event.thread_root {
                let listed = found.iter_mut().find(|(_, _, thread)| thread.root_id == *root);
                if let Some((newest, took_part, thread)) = listed {
                    *newest = at;
                    *took_part |= own;
                    thread.replies = thread.replies.saturating_add(1);
                    thread.latest = Some(thread_message(event));
                    let read = state
                        .threads_read
                        .get(&(room_id.to_owned(), root.clone()))
                        .map(String::as_str);
                    thread.unread = !own && *took_part && read != remote_id(event);
                }
            } else if let Some(id) = remote_id(event) {
                let root = RoomThread {
                    root_id: id.to_owned(),
                    root: thread_message(event),
                    latest: None,
                    replies: 0,
                    unread: false,
                };
                found.push((at, own, root));
            }
        }
        drop(state);
        found.retain(|(_, took_part, thread)| thread.replies > 0 && (*took_part || !mine));
        found.sort_by_key(|(newest, _, _)| std::cmp::Reverse(*newest));
        let start: usize = from.and_then(|from| from.parse().ok()).unwrap_or(0);
        let end = start.saturating_add(PAGE);
        Ok(ThreadsPage {
            next: (end < found.len()).then(|| end.to_string()),
            threads: found
                .into_iter()
                .skip(start)
                .take(PAGE)
                .map(|(_, _, thread)| thread)
                .collect(),
        })
    }

    /// Mark the thread of `root` read up to its newest reply.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn mark_thread_read(&self, room_id: &str, root: &str) {
        let mut state = self.state();
        let items = state.timelines.get(room_id).into_iter().flatten();
        let mut replies = items.filter_map(|item| match &item.body {
            ItemBody::Event(event) if event.thread_root.as_deref() == Some(root) => {
                remote_id(event)
            }
            _ => None,
        });
        if let Some(newest) = replies.next_back().map(ToOwned::to_owned) {
            let thread = (room_id.to_owned(), root.to_owned());
            state.threads_read.insert(thread, newest);
        }
    }

    /// Append a reply from the signed-in user to the thread at `root`, already `Sent`, and
    /// count it on the root.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn send_thread_message(
        &self,
        room_id: &str,
        root: &str,
        body: &str,
    ) -> Result<(), FakeError> {
        self.append_own_text(room_id, body, Some(root), None)
    }

    /// Append a text reply from the signed-in user to the event `in_reply_to`, already
    /// `Sent`. The quote names the replied-to event as loaded when it is in the room's
    /// timeline, and as not loaded otherwise.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn send_reply(
        &self,
        room_id: &str,
        in_reply_to: &str,
        body: &str,
    ) -> Result<(), FakeError> {
        self.append_own_text(room_id, body, None, Some(in_reply_to))
    }

    /// Add the signed-in user's `key` reaction to the event `event_id`, or take it back
    /// when it is already there. A key nobody uses any more goes away.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added;
    /// [`FakeError::UnknownEvent`] for an event not in its timeline.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn toggle_reaction(
        &self,
        room_id: &str,
        event_id: &str,
        key: &str,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::React)?;
        Self::signed_in(&state, Operation::React)?;
        let items = state
            .timelines
            .get_mut(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let event = items
            .iter_mut()
            .find_map(|item| match &mut item.body {
                ItemBody::Event(event) if remote_id(event) == Some(event_id) => Some(event),
                _ => None,
            })
            .ok_or_else(|| FakeError::UnknownEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            })?;
        toggle_own_reaction(&mut event.reactions, key);
        Ok(())
    }

    /// Change the poll `event_id` of `room_id` with `change`.
    fn change_poll(
        &self,
        operation: Operation,
        room_id: &str,
        event_id: &str,
        change: impl FnOnce(&mut Poll),
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, operation)?;
        Self::signed_in(&state, operation)?;
        let poll = state
            .timelines
            .get_mut(room_id)
            .into_iter()
            .flatten()
            .find_map(|item| match &mut item.body {
                ItemBody::Event(event) if remote_id(event) == Some(event_id) => {
                    match &mut event.content {
                        ItemContent::Poll(poll) => Some(poll),
                        _ => None,
                    }
                }
                _ => None,
            })
            .ok_or_else(|| FakeError::UnknownEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            })?;
        change(poll);
        Ok(())
    }

    /// Vote for `answers` in the poll `event_id`, in place of any earlier vote.
    ///
    /// # Errors
    /// [`FakeError::UnknownEvent`] when `room_id` has no such poll.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn vote(
        &self,
        room_id: &str,
        event_id: &str,
        answers: &[String],
    ) -> Result<(), FakeError> {
        self.change_poll(Operation::VotePoll, room_id, event_id, |poll| {
            let voted = poll.answers.iter().any(|answer| answer.mine);
            for answer in &mut poll.answers {
                if std::mem::take(&mut answer.mine) {
                    answer.votes = answer.votes.saturating_sub(1);
                }
                if answers.contains(&answer.id) {
                    answer.mine = true;
                    answer.votes = answer.votes.saturating_add(1);
                }
            }
            let others = poll.voters.saturating_sub(u32::from(voted));
            poll.voters = others.saturating_add(u32::from(!answers.is_empty()));
        })
    }

    /// End the poll `event_id`.
    ///
    /// # Errors
    /// [`FakeError::UnknownEvent`] when `room_id` has no such poll.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn end_poll(&self, room_id: &str, event_id: &str) -> Result<(), FakeError> {
        self.change_poll(Operation::EndPoll, room_id, event_id, |poll| {
            poll.ended = true;
        })
    }

    /// Start `poll` in `room_id`.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn create_poll(&self, room_id: &str, poll: &NewPoll) -> Result<(), FakeError> {
        let answers = (1_u32..).zip(&poll.answers).map(|(id, text)| PollAnswer {
            id: id.to_string(),
            text: text.clone(),
            votes: 0,
            mine: false,
            others: Vec::new(),
        });
        let content = ItemContent::Poll(Poll {
            question: poll.question.clone(),
            answers: answers.collect(),
            max_choices: poll.max_choices,
            disclosed: poll.disclosed,
            voters: 0,
            ended: false,
        });
        self.append_own(room_id, Operation::CreatePoll, content, None, None)
    }

    /// Plan the call `plan` in `room_id`.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn plan_call(
        &self,
        room_id: &str,
        plan: &crate::PlannedCall,
    ) -> Result<(), FakeError> {
        let content = ItemContent::PlannedCall(plan.clone());
        self.append_own(room_id, Operation::PlanCall, content, None, None)
    }

    /// Send a read receipt for `room_id`: its unread counts go back to zero.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn mark_read(&self, room_id: &str, private: bool) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::MarkRead)?;
        Self::signed_in(&state, Operation::MarkRead)?;
        let room = state
            .rooms
            .iter_mut()
            .find(|room| room.room_id == room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        room.unread = UnreadCounts::default();
        room.marks.unread = false;
        state.unread_from.remove(room_id);
        if private {
            state.read_in_private.insert(room_id.to_owned());
        } else {
            state.read_in_private.remove(room_id);
        }
        let sent = state.receipts.entry(room_id.to_owned()).or_default();
        *sent = sent.saturating_add(1);
        Ok(())
    }

    /// Mark `room_id` unread, whatever has been read in it.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn mark_unread(&self, room_id: &str) -> Result<(), FakeError> {
        self.mark(Operation::MarkUnread, room_id, |marks| marks.unread = true)?;
        self.state().unread_from.remove(room_id);
        Ok(())
    }

    /// Mark `room_id` unread from its event `event_id` on.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn mark_unread_from(&self, room_id: &str, event_id: &str) -> Result<(), FakeError> {
        self.mark(Operation::MarkUnread, room_id, |marks| marks.unread = true)?;
        self.state()
            .unread_from
            .insert(room_id.to_owned(), event_id.to_owned());
        Ok(())
    }

    /// The event `room_id` was marked unread from; `None` once it is read.
    #[must_use]
    pub fn unread_from(&self, room_id: &str) -> Option<String> {
        self.state().unread_from.get(room_id).cloned()
    }

    /// Give `room_id` the tag `tag`, in place of the one it has.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_room_tag(&self, room_id: &str, tag: crate::RoomTag) -> Result<(), FakeError> {
        self.mark(Operation::TagRoom, room_id, |marks| marks.tag = tag)
    }

    /// Archive `room_id`, or bring it back.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_room_archived(&self, room_id: &str, archived: bool) -> Result<(), FakeError> {
        self.mark(Operation::TagRoom, room_id, |marks| marks.archived = archived)
    }

    /// Put `room_id` under the heading `section`, or under none.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_own_section(
        &self,
        room_id: &str,
        section: Option<String>,
    ) -> Result<(), FakeError> {
        self.mark(Operation::TagRoom, room_id, |marks| {
            marks.own_section = section;
            marks.place = None;
        })
    }

    /// Put `room_id` at `place` under its heading.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn place_room(
        &self,
        room_id: &str,
        place: photon_api::room_menu::Place,
    ) -> Result<(), FakeError> {
        self.mark(Operation::TagRoom, room_id, |marks| marks.place = Some(place))
    }

    /// Sort the space `room_id` among the others by `order`.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn order_space(&self, room_id: &str, order: String) -> Result<(), FakeError> {
        self.mark(Operation::TagRoom, room_id, |marks| {
            marks.space_order = Some(order);
        })
    }

    fn mark(
        &self,
        operation: Operation,
        room_id: &str,
        change: impl FnOnce(&mut crate::RoomMarks),
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, operation)?;
        Self::signed_in(&state, operation)?;
        let room = state
            .rooms
            .iter_mut()
            .find(|room| room.room_id == room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        change(&mut room.marks);
        drop(state);
        Ok(())
    }

    /// Whether the last receipt [`Self::mark_read`] sent was private.
    #[must_use]
    pub fn last_receipt_was_private(&self, room_id: &str) -> bool {
        self.state().read_in_private.contains(room_id)
    }

    /// Keep the bytes of a picture that was sent, for [`Self::uploads`].
    pub fn note_upload(&self, bytes: Vec<u8>) {
        self.state().uploads.push(bytes);
    }

    /// The bytes of each file, room picture and own picture sent, oldest first.
    #[must_use]
    pub fn uploads(&self) -> Vec<Vec<u8>> {
        self.state().uploads.clone()
    }

    /// How many read receipts [`Self::mark_read`] has sent for `room_id`.
    #[must_use]
    pub fn receipts_sent(&self, room_id: &str) -> u32 {
        self.state().receipts.get(room_id).copied().unwrap_or(0)
    }

    /// Replace the text of the event `event_id`, which this account sent, and mark it edited.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added;
    /// [`FakeError::UnknownEvent`] for an event not in its timeline;
    /// [`FakeError::NotEditable`] for someone else's event or one that is not text.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn edit(&self, room_id: &str, event_id: &str, body: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Edit)?;
        Self::signed_in(&state, Operation::Edit)?;
        let items = state
            .timelines
            .get_mut(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let event = items
            .iter_mut()
            .find_map(|item| match &mut item.body {
                ItemBody::Event(event) if remote_id(event) == Some(event_id) => Some(event),
                _ => None,
            })
            .ok_or_else(|| FakeError::UnknownEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            })?;
        let own_text =
            event.send_state.is_some() && matches!(event.content, ItemContent::Text { .. });
        if !own_text {
            return Err(FakeError::NotEditable {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            });
        }
        event.content = ItemContent::Text {
            body: body.to_owned(),
        };
        event.edited = true;
        Ok(())
    }

    /// Delete the event `event_id`, which this account sent or, with the power to, somebody
    /// else's: it stays in the timeline as a redacted placeholder, the way the server shows it.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added;
    /// [`FakeError::UnknownEvent`] for an event not in its timeline;
    /// [`FakeError::NotDeletable`] for someone else's event without the power to delete it;
    /// [`FakeError::EditsLeft`] once after [`Self::keep_next_edits`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn redact(
        &self,
        room_id: &str,
        event_id: &str,
        reason: Option<&str>,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Redact)?;
        Self::signed_in(&state, Operation::Redact)?;
        let others = state
            .rooms
            .iter()
            .any(|room| room.room_id == room_id && room.powers.redact_others);
        let items = state
            .timelines
            .get_mut(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let event = items
            .iter_mut()
            .find_map(|item| match &mut item.body {
                ItemBody::Event(event) if remote_id(event) == Some(event_id) => Some(event),
                _ => None,
            })
            .ok_or_else(|| FakeError::UnknownEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            })?;
        if event.send_state.is_none() && !others {
            return Err(FakeError::NotDeletable {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            });
        }
        event.content = ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        };
        event.reactions.clear();
        event.edited = false;
        state
            .delete_reasons
            .push((event_id.to_owned(), reason.map(ToOwned::to_owned)));
        if std::mem::take(&mut state.edits_stay) {
            return Err(FakeError::EditsLeft {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            });
        }
        Ok(())
    }

    /// Delete the next message but not its edits.
    pub fn keep_next_edits(&self) {
        self.state().edits_stay = true;
    }

    /// The events deleted so far, in order, with the reason given for each.
    #[must_use]
    pub fn delete_reasons(&self) -> Vec<(String, Option<String>)> {
        self.state().delete_reasons.clone()
    }

    /// Leave the next message or file this account sends unsent for `reason`, queued as the real
    /// client leaves one the homeserver would not take.
    pub fn leave_next_unsent(&self, reason: SendFailure) {
        self.state().next_unsent = Some(reason);
    }

    /// Send the unsent message queued as `transaction_id`: it is `Sent` where it stands.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added; [`FakeError::NotQueued`] when
    /// no unsent message has that id.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn retry_send(&self, room_id: &str, transaction_id: &str) -> Result<(), FakeError> {
        self.with_unsent(Operation::RetrySend, room_id, transaction_id, |items, at| {
            if let Some(ItemBody::Event(event)) = items.get_mut(at).map(|item| &mut item.body) {
                event.send_state = Some(SendState::Sent);
            }
        })
    }

    /// Send the message `event_id` of `room_id` on to the room `to`, as this account's own.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added;
    /// [`FakeError::UnknownEvent`] when `room_id` has no such message.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn forward(&self, room_id: &str, event_id: &str, to: &str) -> Result<(), FakeError> {
        let content = self
            .state()
            .timelines
            .get(room_id)
            .into_iter()
            .flatten()
            .find_map(|item| match &item.body {
                ItemBody::Event(event) if remote_id(event) == Some(event_id) => {
                    Some(event.content.clone())
                }
                _ => None,
            })
            .ok_or_else(|| FakeError::UnknownEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
            })?;
        self.append_own(to, Operation::Forward, content, None, None)
    }

    /// Have the key backup hold the keys that are asked for.
    #[must_use]
    pub fn with_keys_in_backup(self) -> Self {
        self.state().key_asked = crate::KeyAsked::Found;
        self
    }

    /// Ask again for the key of a message; the message itself does not change.
    ///
    /// # Errors
    /// The failure set with [`Self::fail_next`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn ask_for_key(
        &self,
        _room_id: &str,
        _event_id: &str,
    ) -> Result<crate::KeyAsked, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::AskForKey)?;
        Ok(state.key_asked)
    }

    /// Every version of the message `event_id` of `room_id`, newest first: what it says now, and
    /// a made-up first version.
    ///
    /// # Errors
    /// The failure set with [`Self::fail_next`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn message_edits(
        &self,
        _room_id: &str,
        event_id: &str,
    ) -> Result<Vec<crate::MessageVersion>, FakeError> {
        Self::check(&mut self.state(), Operation::Edits)?;
        Ok([(120_000, "now"), (60_000, "first")]
            .map(|(timestamp_ms, said)| crate::MessageVersion {
                timestamp_ms,
                body: Some(format!("{event_id} {said}")),
            })
            .into())
    }

    /// Report the message `event_id` of `room_id`; [`Self::reports`] hands it back.
    ///
    /// # Errors
    /// The failure set with [`Self::fail_next`]; [`FakeError::NotSignedIn`] without a session.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn report(
        &self,
        room_id: &str,
        event_id: &str,
        reason: Option<&str>,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Report)?;
        Self::signed_in(&state, Operation::Report)?;
        state.reports.push(FakeReport {
            room_id: room_id.to_owned(),
            event_id: event_id.to_owned(),
            reason: reason.map(str::to_owned),
        });
        Ok(())
    }

    /// Test helper: every message reported, oldest first.
    #[must_use]
    pub fn reports(&self) -> Vec<FakeReport> {
        self.state().reports.clone()
    }

    /// A stand-in for the source of the message `event_id` of `room_id`: only its id.
    ///
    /// # Errors
    /// The failure set with [`Self::fail_next`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn message_source(
        &self,
        _room_id: &str,
        event_id: &str,
    ) -> Result<crate::MessageSource, FakeError> {
        Self::check(&mut self.state(), Operation::Source)?;
        Ok(crate::MessageSource {
            original: format!("{{\n  \"event_id\": \"{event_id}\"\n}}"),
            edit: None,
        })
    }

    /// Drop the message queued as `transaction_id`, unsent or still on its way.
    ///
    /// # Errors
    /// As [`Self::retry_send`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn delete_unsent(
        &self,
        room_id: &str,
        transaction_id: &str,
    ) -> Result<(), FakeError> {
        self.with_unsent(Operation::DeleteUnsent, room_id, transaction_id, |items, at| {
            items.remove(at);
        })
    }

    fn with_unsent(
        &self,
        operation: Operation,
        room_id: &str,
        transaction_id: &str,
        change: impl FnOnce(&mut Vec<TimelineItem>, usize),
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, operation)?;
        Self::signed_in(&state, operation)?;
        let items = state
            .timelines
            .get_mut(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let at = items
            .iter()
            .position(|item| match &item.body {
                ItemBody::Event(event) => {
                    matches!(event.send_state, Some(SendState::Failed { .. } | SendState::Sending))
                        && matches!(&event.event_ref, EventRef::LocalEcho { transaction_id: id } if id == transaction_id)
                }
                _ => false,
            })
            .ok_or_else(|| FakeError::NotQueued {
                room_id: room_id.to_owned(),
                transaction_id: transaction_id.to_owned(),
            })?;
        change(items, at);
        drop(state);
        Ok(())
    }

    /// Append the file `filename` from the signed-in user, already `Sent`: a picture when the
    /// name says it is one, a file card otherwise. Its media is a made-up `mxc://` URI. With
    /// `in_reply_to` it answers that message.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn send_file(
        &self,
        room_id: &str,
        filename: &str,
        bytes: &[u8],
        details: crate::MediaDetails,
        caption: Option<&str>,
        in_reply_to: Option<&str>,
    ) -> Result<(), FakeError> {
        let content = self.file_content(filename, bytes, details, caption);
        self.append_own(room_id, Operation::SendFile, content, None, in_reply_to)?;
        self.state().uploads.push(bytes.to_vec());
        Ok(())
    }

    /// Append the file `filename` from the signed-in user to the thread at `root`, already
    /// `Sent`, and count it on the root; like [`Self::send_file`] otherwise.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn send_thread_file(
        &self,
        room_id: &str,
        root: &str,
        filename: &str,
        bytes: &[u8],
        details: crate::MediaDetails,
        caption: Option<&str>,
    ) -> Result<(), FakeError> {
        let content = self.file_content(filename, bytes, details, caption);
        self.append_own(room_id, Operation::SendFile, content, Some(root), None)?;
        self.state().uploads.push(bytes.to_vec());
        Ok(())
    }

    /// Append a voice message from the signed-in user, already `Sent`, to the room or to the
    /// thread at `root`; like [`Self::send_file`] otherwise.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    pub fn send_voice(
        &self,
        room_id: &str,
        root: Option<&str>,
        filename: &str,
        bytes: &[u8],
        note: crate::VoiceNote,
        in_reply_to: Option<&str>,
    ) -> Result<(), FakeError> {
        let mxc = format!("mxc://fake.local/sent-{filename}");
        let content = ItemContent::Voice {
            name: filename.to_owned(),
            size: u64::try_from(bytes.len()).ok(),
            media: Media::plain(&mxc),
            length: Some(note.length),
            loudness: note.loudness,
        };
        self.set_media(&mxc, bytes.to_vec());
        self.append_own(room_id, Operation::SendFile, content, root, in_reply_to)
    }

    /// What a sent file shows as: a picture when the name says it is one, a file card
    /// otherwise. Its media is a made-up `mxc://` URI.
    fn file_content(
        &self,
        filename: &str,
        bytes: &[u8],
        details: crate::MediaDetails,
        caption: Option<&str>,
    ) -> ItemContent {
        let (width, height) = details.size.unzip();
        let caption = caption.map(ToOwned::to_owned);
        let mxc = format!("mxc://fake.local/sent-{filename}");
        let media = if let Some(poster) = details.poster {
            let still = format!("{mxc}-still");
            self.set_media(&still, poster.jpeg);
            Media::plain_with_thumbnail(&mxc, &still)
        } else {
            Media::plain(&mxc)
        };
        if crate::is_image(filename) {
            ItemContent::Image {
                body: caption.unwrap_or_else(|| filename.to_owned()),
                media,
                width,
                height,
                moves: filename.to_lowercase().ends_with(".gif"),
            }
        } else if crate::content_type(filename).starts_with("video/") {
            ItemContent::Video {
                name: filename.to_owned(),
                caption,
                size: u64::try_from(bytes.len()).ok(),
                media,
                width,
                height,
                length: details.length,
            }
        } else {
            ItemContent::File {
                name: filename.to_owned(),
                size: u64::try_from(bytes.len()).ok(),
                media,
                caption,
            }
        }
    }

    fn append_own_text(
        &self,
        room_id: &str,
        body: &str,
        thread_root: Option<&str>,
        in_reply_to: Option<&str>,
    ) -> Result<(), FakeError> {
        let content = ItemContent::Text {
            body: body.to_owned(),
        };
        self.append_own(
            room_id,
            Operation::SendMessage,
            content,
            thread_root,
            in_reply_to,
        )
    }

    fn append_own(
        &self,
        room_id: &str,
        operation: Operation,
        content: ItemContent,
        thread_root: Option<&str>,
        in_reply_to: Option<&str>,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, operation)?;
        let user_id = Self::signed_in(&state, operation)?.user_id.clone();
        state.next_local = state.next_local.saturating_add(1);
        let local = format!("local-{}", state.next_local);
        let in_reply_to = in_reply_to.map(|event_id| ReplyQuote {
            event_id: event_id.to_owned(),
            quoted: state
                .timelines
                .get(room_id)
                .into_iter()
                .flatten()
                .find_map(|item| match &item.body {
                    ItemBody::Event(event) if remote_id(event) == Some(event_id) => {
                        Some(QuotedEvent {
                            sender: event.sender.clone(),
                            content: event.content.clone(),
                            decryption: event.decryption.clone(),
                        })
                    }
                    _ => None,
                }),
        });
        let item = TimelineItem {
            id: local.clone(),
            body: ItemBody::Event(Box::new(EventItem {
                event_ref: EventRef::LocalEcho {
                    transaction_id: local,
                },
                sender: Sender {
                    avatar: None,
                    user_id,
                    display_name: None,
                },
                timestamp_ms: 0,
                content,
                decryption: Decryption::Plain,
                send_state: Some(state.next_unsent.take().map_or(SendState::Sent, |reason| {
                    SendState::Failed { reason }
                })),
                thread_root: thread_root.map(ToOwned::to_owned),
                thread_replies: 0,
                in_reply_to,
                reactions: Vec::new(),
                edited: false,
                highlighted: false,
                formatted: None,
                readers: Vec::new(),
                mentions: Vec::new(),
            })),
        };
        let items = state
            .timelines
            .get_mut(room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        if let Some(root) = thread_root {
            for item in items.iter_mut() {
                if let ItemBody::Event(event) = &mut item.body
                    && remote_id(event) == Some(root)
                {
                    event.thread_replies = event.thread_replies.saturating_add(1);
                }
            }
        }
        items.push(item);
        Ok(())
    }

    /// Add `room` to the room list, joined and with an empty timeline, and return its row.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn create_room(&self, room: &NewRoom) -> Result<RoomSummary, FakeError> {
        self.create(room, RoomKind::Room)
    }

    /// Make a space of `space`, which reaches the list like a room.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn create_space(&self, space: &NewRoom) -> Result<RoomSummary, FakeError> {
        let children = Vec::new();
        self.create(space, RoomKind::Space { children })
    }

    fn create(&self, room: &NewRoom, kind: RoomKind) -> Result<RoomSummary, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::CreateRoom)?;
        Self::signed_in(&state, Operation::CreateRoom)?;
        state.next_local = state.next_local.saturating_add(1);
        let room_id = format!("!created-{}:fake.invalid", state.next_local);
        let name = room.name.trim();
        let summary = RoomSummary {
            powers: crate::RoomPowers::default(),
            marks: crate::RoomMarks::default(),
            topic: Some(room.topic.trim().to_owned()).filter(|topic| !topic.is_empty()),
            versions: crate::RoomVersions::default(),
            public: false,
            call: Vec::new(),
            call_intent: crate::CallIntent::Unspecified,
            avatar: None,
            display_name: if name.is_empty() {
                room_id.clone()
            } else {
                name.to_owned()
            },
            room_id,
            encrypted: kind == RoomKind::Room && room.privacy == RoomPrivacy::Private,
            unread: UnreadCounts::default(),
            membership: Membership::Joined,
            kind,
        };
        state.timelines.insert(summary.room_id.clone(), Vec::new());
        state.rooms.push(summary.clone());
        Ok(summary)
    }

    /// What the space `space_id` holds: what [`Self::set_space_children`] gave it, as changed.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a space given nothing.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn space_children(&self, space_id: &str) -> Result<SpaceChildren, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SpaceChildren)?;
        Self::signed_in(&state, Operation::SpaceChildren)?;
        let children = state.space_children.get(space_id).cloned();
        children.ok_or_else(|| FakeError::UnknownRoom {
            room_id: space_id.to_owned(),
        })
    }

    /// Make `edit` to what the space `space_id` holds.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a space given nothing, and for a child it does not have.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn edit_space_child(
        &self,
        space_id: &str,
        edit: &SpaceChildEdit,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::EditSpaceChild)?;
        Self::signed_in(&state, Operation::EditSpaceChild)?;
        let State {
            rooms,
            space_children,
            ..
        } = &mut *state;
        let unknown = |room_id: &str| FakeError::UnknownRoom {
            room_id: room_id.to_owned(),
        };
        let held = space_children
            .get_mut(space_id)
            .ok_or_else(|| unknown(space_id))?;
        match edit {
            SpaceChildEdit::Add(room_id) => {
                let room = rooms.iter().find(|room| room.room_id == *room_id);
                let room = room.ok_or_else(|| unknown(room_id))?;
                held.children.push(SpaceChild {
                    room_id: room_id.clone(),
                    name: Some(room.display_name.clone()),
                    avatar: None,
                    order: None,
                    joined: true,
                });
            }
            SpaceChildEdit::Remove(room_id) => {
                held.children.retain(|child| child.room_id != *room_id);
            }
            SpaceChildEdit::Order(room_id, order) => {
                let child = held
                    .children
                    .iter_mut()
                    .find(|child| child.room_id == *room_id);
                child.ok_or_else(|| unknown(room_id))?.order = Some(order.clone());
                held.children
                    .sort_by_key(|child| (child.order.is_none(), child.order.clone()));
            }
        }
        Ok(())
    }

    /// The rooms given with [`Self::with_space_rooms`], two to a page.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a space given none.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn space_rooms(
        &self,
        space_id: &str,
        since: Option<String>,
    ) -> Result<RoomPage, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SpaceRooms)?;
        Self::signed_in(&state, Operation::SpaceRooms)?;
        let rooms = state
            .space_rooms
            .get(space_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: space_id.to_owned(),
            })?;
        Ok(page_of(&rooms.iter().collect::<Vec<_>>(), since))
    }

    /// The rooms given with [`Self::with_public_rooms`] whose name has `query` in it, two to a
    /// page.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn public_rooms(
        &self,
        query: &str,
        since: Option<String>,
    ) -> Result<RoomPage, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::PublicRooms)?;
        Self::signed_in(&state, Operation::PublicRooms)?;
        let query = query.trim().to_lowercase();
        let found: Vec<_> = state
            .public_rooms
            .iter()
            .filter(|room| {
                let name = room.name.as_deref().unwrap_or_default();
                name.to_lowercase().contains(&query)
            })
            .collect();
        Ok(page_of(&found, since))
    }

    /// The room put at `address` with [`Self::with_room_elsewhere`].
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] when there is none.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn look_up_room(&self, address: &str) -> Result<FoundRoom, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::LookUpRoom)?;
        Self::signed_in(&state, Operation::LookUpRoom)?;
        state
            .elsewhere
            .get(address)
            .cloned()
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: address.to_owned(),
            })
    }

    /// Ask to be let in to the room put at `address` with [`Self::with_room_elsewhere`].
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for an address nothing was put at; [`FakeError::NotInvited`]
    /// for a room that takes no requests; [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn ask_to_join(
        &self,
        address: &str,
        reason: Option<String>,
    ) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::AskToJoin)?;
        Self::signed_in(&state, Operation::AskToJoin)?;
        let State {
            elsewhere,
            requests,
            ..
        } = &mut *state;
        let found = elsewhere
            .get_mut(address)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: address.to_owned(),
            })?;
        if found.requests != JoinRequests::Open {
            return Err(FakeError::NotInvited);
        }
        found.requests = JoinRequests::Sent;
        requests.push((found.room_id.clone(), reason));
        Ok(())
    }

    /// Each room this account asked to join, and what it said.
    #[must_use]
    pub fn asked_to_join(&self) -> Vec<(String, Option<String>)> {
        self.state().requests.clone()
    }

    /// Take back the request to join `room_id`.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not asked; [`FakeError::SignedOut`] when
    /// nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn take_back_request(&self, room_id: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::TakeBackRequest)?;
        Self::signed_in(&state, Operation::TakeBackRequest)?;
        let State {
            elsewhere,
            requests,
            ..
        } = &mut *state;
        requests.retain(|(asked, _)| asked != room_id);
        elsewhere
            .values_mut()
            .find(|room| room.room_id == room_id && room.requests == JoinRequests::Sent)
            .map(|room| room.requests = JoinRequests::Open)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })
    }

    /// Join the room put at `address` with [`Self::with_room_elsewhere`], and return its row.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] when there is none; [`FakeError::NotInvited`] when it is
    /// [`RoomEntry::InviteOnly`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn join_room(&self, address: &str) -> Result<RoomSummary, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::JoinRoom)?;
        Self::signed_in(&state, Operation::JoinRoom)?;
        let found = state
            .elsewhere
            .get_mut(address)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: address.to_owned(),
            })?;
        if found.entry == RoomEntry::InviteOnly {
            return Err(FakeError::NotInvited);
        }
        found.joined = true;
        let summary = RoomSummary {
            powers: crate::RoomPowers::default(),
            marks: crate::RoomMarks::default(),
            topic: None,
            versions: crate::RoomVersions::default(),
            public: false,
            call: Vec::new(),
            call_intent: crate::CallIntent::Unspecified,
            avatar: None,
            room_id: found.room_id.clone(),
            display_name: found.name.clone().unwrap_or_else(|| address.to_owned()),
            encrypted: false,
            unread: UnreadCounts::default(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
        };
        state.timelines.insert(summary.room_id.clone(), Vec::new());
        state.rooms.push(summary.clone());
        drop(state);
        Ok(summary)
    }

    /// The invite to `room_id` was sent by `user_id`, who calls themselves `name`.
    #[must_use]
    pub fn with_inviter(self, room_id: &str, user_id: &str, name: Option<&str>) -> Self {
        self.state().inviters.insert(
            room_id.to_owned(),
            crate::Inviter {
                user_id: user_id.to_owned(),
                name: name.map(str::to_owned),
                message: None,
                shared: Vec::new(),
            },
        );
        self
    }

    /// The invite to `room_id`, from [`Self::with_inviter`], says `message`.
    #[must_use]
    pub fn with_invite_message(self, room_id: &str, message: &str) -> Self {
        if let Some(inviter) = self.state().inviters.get_mut(room_id) {
            inviter.message = Some(message.to_owned());
        }
        self
    }

    /// Who sent the invite to `room_id`, as [`Self::with_inviter`] said.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn inviter(&self, room_id: &str) -> Result<Option<crate::Inviter>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Inviter)?;
        Self::signed_in(&state, Operation::Inviter)?;
        Ok(state.inviters.get(room_id).cloned().map(|mut inviter| {
            inviter.shared = state.rooms_with(&inviter.user_id);
            inviter
        }))
    }

    /// The rooms `user_id` invited the account to, as [`Self::with_inviter`] said, sorted.
    #[must_use]
    pub fn invites_from(&self, user_id: &str) -> Vec<String> {
        let state = self.state();
        let mut from: Vec<String> = state
            .rooms
            .iter()
            .filter(|room| room.membership == Membership::Invited)
            .filter(|room| {
                let inviter = state.inviters.get(&room.room_id);
                inviter.is_some_and(|inviter| inviter.user_id == user_id)
            })
            .map(|room| room.room_id.clone())
            .collect();
        drop(state);
        from.sort();
        from
    }

    /// Join the room `room_id` the account is invited to, and return its row.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn accept_invite(&self, room_id: &str) -> Result<RoomSummary, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::AcceptInvite)?;
        Self::signed_in(&state, Operation::AcceptInvite)?;
        let room = state
            .rooms
            .iter_mut()
            .find(|room| room.room_id == room_id)
            .ok_or_else(|| FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        room.membership = Membership::Joined;
        Ok(room.clone())
    }

    /// Turn down the invite to `room_id`: the room leaves the list, as a left room does.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn decline_invite(&self, room_id: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::DeclineInvite)?;
        Self::signed_in(&state, Operation::DeclineInvite)?;
        state.drop_room(room_id)
    }

    /// Leave the joined room `room_id`: it leaves the list.
    ///
    /// # Errors
    /// [`FakeError::UnknownRoom`] for a room that was not added, or was left before.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn leave_room(&self, room_id: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::LeaveRoom)?;
        Self::signed_in(&state, Operation::LeaveRoom)?;
        state.drop_room(room_id)
    }

    /// Open a direct message with `user_id` and return its room id: the room already started
    /// with that user, or a new joined, encrypted direct room named after them.
    ///
    /// # Errors
    /// [`FakeError::InvalidUserId`] or [`FakeError::OwnUserId`], as the real client refuses them.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn start_dm(&self, user_id: &str) -> Result<String, FakeError> {
        self.open_dm(&[user_id.to_owned()])
    }

    /// Open the direct chat with all of `user_ids`, as [`Self::start_dm`], named after them.
    ///
    /// # Errors
    /// As [`Self::start_dm`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn start_group_dm(&self, user_ids: &[String]) -> Result<String, FakeError> {
        self.open_dm(user_ids)
    }

    fn open_dm(&self, user_ids: &[String]) -> Result<String, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::StartDm)?;
        let own = Self::signed_in(&state, Operation::StartDm)?.user_id.clone();
        let own = UserId::parse(own).ok();
        let target = |user_id: &String| {
            dm_target(own.as_deref(), user_id)
                .map(|target| target.to_string())
                .map_err(|error| match error {
                    StartDmError::OwnUserId => FakeError::OwnUserId,
                    _ => FakeError::InvalidUserId {
                        user_id: user_id.trim().to_owned(),
                    },
                })
        };
        let mut targets = user_ids.iter().map(target).collect::<Result<Vec<_>, _>>()?;
        targets.sort_unstable();
        let target = targets.join(", ");
        if let Some(room_id) = state.dms.get(&target)
            && state.rooms.iter().any(|room| room.room_id == *room_id)
        {
            return Ok(room_id.clone());
        }
        state.next_local = state.next_local.saturating_add(1);
        let room_id = format!("!dm-{}:fake.invalid", state.next_local);
        state.rooms.push(RoomSummary {
            powers: crate::RoomPowers::default(),
            marks: crate::RoomMarks::default(),
            topic: None,
            versions: crate::RoomVersions::default(),
            public: false,
            call: Vec::new(),
            call_intent: crate::CallIntent::Unspecified,
            avatar: None,
            room_id: room_id.clone(),
            display_name: target.clone(),
            encrypted: true,
            unread: UnreadCounts::default(),
            membership: Membership::Joined,
            kind: RoomKind::Direct,
        });
        state.timelines.insert(room_id.clone(), Vec::new());
        state.dms.insert(target, room_id.clone());
        Ok(room_id)
    }

    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn encryption_status(&self) -> Result<EncryptionStatus, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::EncryptionStatus)?;
        Self::signed_in(&state, Operation::EncryptionStatus)?;
        Ok(state.status.clone())
    }

    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn verification_state(&self) -> Result<VerificationState, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::VerificationState)?;
        Self::signed_in(&state, Operation::VerificationState)?;
        Ok(state.verification.clone())
    }

    /// Restore secrets from `key`; on success recovery reads `Enabled` and history `Available`.
    ///
    /// # Errors
    /// [`FakeError::InvalidRecoveryKey`] unless `key` matches [`Self::with_recovery_key`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn recover(&self, key: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Recover)?;
        Self::signed_in(&state, Operation::Recover)?;
        let known = state.recovery_key.as_deref() == Some(key)
            || state.recovery_passphrase.as_deref() == Some(key);
        if !known {
            return Err(FakeError::InvalidRecoveryKey);
        }
        state.status.recovery = RecoveryStatus::Enabled;
        state.status.older_history = OlderHistory::Available;
        Ok(())
    }

    /// Run one step of the verification flow: allowed when a flow runs and `accepts` the
    /// current state; a terminal `next` ends the flow.
    fn advance(
        &self,
        accepts: fn(&VerificationState) -> bool,
        next: VerificationState,
    ) -> Result<VerificationState, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Verify)?;
        Self::signed_in(&state, Operation::Verify)?;
        if !state.flow_active || !accepts(&state.verification) {
            return Err(FakeError::NoVerification);
        }
        state.flow_active = !next.is_terminal();
        state.verification = next.clone();
        Ok(next)
    }

    /// Start verifying this account's other sessions. The flow reads `Requested`.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn start_verification(&self) -> Result<VerificationState, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Verify)?;
        Self::signed_in(&state, Operation::Verify)?;
        state.flow_active = true;
        state.verification = VerificationState::Requested;
        Ok(VerificationState::Requested)
    }

    /// Start verifying the other person in the direct message `room_id`, one started with
    /// [`Self::start_dm`]. Returns their user id; the flow reads `Requested`.
    ///
    /// # Errors
    /// [`FakeError::NotDirect`] unless `room_id` is such a direct message.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn start_user_verification(
        &self,
        room_id: &str,
    ) -> Result<(String, VerificationState), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Verify)?;
        Self::signed_in(&state, Operation::Verify)?;
        let target = state
            .dms
            .iter()
            .find(|(_, room)| room.as_str() == room_id)
            .map(|(user, _)| user.clone())
            .ok_or_else(|| FakeError::NotDirect {
                room_id: room_id.to_owned(),
            })?;
        state.flow_active = true;
        state.verification = VerificationState::Requested;
        Ok((target, VerificationState::Requested))
    }

    /// Test helper: another user asks us to verify. Read it with [`Self::take_incoming_verification`].
    pub fn receive_verification_request(&self, user_id: &str) {
        let mut state = self.state();
        state.flow_active = true;
        state.verification = VerificationState::Requested;
        state.incoming = Some(user_id.to_owned());
    }

    /// Who is signed in, by user id.
    #[must_use]
    pub fn signed_in_as(&self) -> Option<String> {
        let state = self.state();
        state.session.as_ref().map(|session| session.user_id.clone())
    }

    /// Test helper: the homeserver ends the session, as when a token refresh is refused. The
    /// account is signed out and nothing is saved. Read it with [`Self::take_session_ended`].
    pub fn end_session(&self) {
        let mut state = self.state();
        state.session = None;
        state.saved = None;
        state.session_ended = true;
    }

    /// Whether the session ended since the last call.
    #[must_use]
    pub fn take_session_ended(&self) -> bool {
        std::mem::take(&mut self.state().session_ended)
    }

    /// Tell the room `room_id` whether this account is typing.
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in; [`FakeError::UnknownRoom`] for a
    /// room that was not added.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_typing(&self, room_id: &str, typing: bool) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Typing)?;
        Self::signed_in(&state, Operation::Typing)?;
        if !state.timelines.contains_key(room_id) {
            return Err(FakeError::UnknownRoom {
                room_id: room_id.to_owned(),
            });
        }
        state.typing_sent.insert(room_id.to_owned(), typing);
        Ok(())
    }

    /// The last typing notice sent in `room_id`; `None` when none was.
    #[must_use]
    pub fn typing_sent(&self, room_id: &str) -> Option<bool> {
        self.state().typing_sent.get(room_id).copied()
    }

    /// Test helper: `names` are now typing in `room_id`; an empty list means nobody is. Read it
    /// with [`Self::take_others_typing`].
    pub fn set_others_typing(&self, room_id: &str, names: &[&str]) {
        self.state().others_typing.insert(
            room_id.to_owned(),
            names.iter().map(|name| (*name).to_owned()).collect(),
        );
    }

    /// Who else is typing in `room_id`, if that changed since the last call.
    #[must_use]
    pub fn take_others_typing(&self, room_id: &str) -> Option<Vec<String>> {
        self.state().others_typing.remove(room_id)
    }

    /// Test helper: these people in `room_id` have a new identity. Read them with
    /// [`Self::take_changed_identities`].
    pub fn set_changed_identities(&self, room_id: &str, people: Vec<ChangedIdentity>) {
        let mut state = self.state();
        state.changed_identities.insert(room_id.to_owned(), people);
        state.unread_identities.insert(room_id.to_owned());
    }

    /// Whose identity changed in `room_id`, if that is new since the last call.
    #[must_use]
    pub fn take_changed_identities(&self, room_id: &str) -> Option<Vec<ChangedIdentity>> {
        let mut state = self.state();
        state
            .unread_identities
            .remove(room_id)
            .then(|| state.changed_identities.get(room_id).cloned())
            .flatten()
    }

    /// Accept the new identity of `user_id`.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn accept_identity(&self, user_id: &str) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::AcceptIdentity)?;
        Self::signed_in(&state, Operation::AcceptIdentity)?;
        let state = &mut *state;
        for (room, people) in &mut state.changed_identities {
            let before = people.len();
            people.retain(|person| person.user_id != user_id);
            if people.len() != before {
                state.unread_identities.insert(room.clone());
            }
        }
        Ok(())
    }

    /// Test helper: the encryption status changes to `status` on its own, as the SDK reports
    /// it. Read the change with [`Self::take_encryption_status_change`].
    pub fn change_encryption_status(&self, status: EncryptionStatus) {
        let mut state = self.state();
        state.status = status.clone();
        state.status_change = Some(status);
    }

    /// The encryption status, if it changed on its own since the last call.
    #[must_use]
    pub fn take_encryption_status_change(&self) -> Option<EncryptionStatus> {
        self.state().status_change.take()
    }

    /// Test helper: sync moves to `status`. Read it with [`Self::take_sync_status`].
    pub fn set_sync_status(&self, status: SyncStatus) {
        self.state().sync_status = Some(status);
    }

    /// The sync status, if it changed since the last call.
    #[must_use]
    pub fn take_sync_status(&self) -> Option<SyncStatus> {
        self.state().sync_status.take()
    }

    /// Start sync again; it reports [`SyncStatus::Running`].
    ///
    /// # Errors
    /// [`FakeError::SignedOut`] when nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn restart_sync(&self) -> Result<(), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RestartSync)?;
        Self::signed_in(&state, Operation::RestartSync)?;
        state.sync_restarts = state.sync_restarts.saturating_add(1);
        state.sync_status = Some(SyncStatus::Running);
        Ok(())
    }

    /// How many times [`Self::restart_sync`] succeeded.
    #[must_use]
    pub fn sync_restarts(&self) -> u32 {
        self.state().sync_restarts
    }

    /// The user id of a request that arrived and has not been taken yet.
    #[must_use]
    pub fn take_incoming_verification(&self) -> Option<String> {
        self.state().incoming.take()
    }

    /// Accept the request: the flow reads `Ready` for emoji.
    ///
    /// # Errors
    /// [`FakeError::NoVerification`] unless a request waits to be accepted.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn accept_verification(&self) -> Result<VerificationState, FakeError> {
        self.advance(
            |state| matches!(state, VerificationState::Requested),
            VerificationState::Ready {
                sas: true,
                qr_show: false,
                qr_scan: false,
            },
        )
    }

    /// Start the emoji comparison.
    ///
    /// # Errors
    /// [`FakeError::NoVerification`] unless the flow is `Ready`.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn start_sas(&self) -> Result<VerificationState, FakeError> {
        let emoji = [
            ("\u{1F436}", "Dog"),
            ("\u{1F431}", "Cat"),
            ("\u{1F981}", "Lion"),
            ("\u{1F434}", "Horse"),
            ("\u{1F984}", "Unicorn"),
            ("\u{1F437}", "Pig"),
            ("\u{1F418}", "Elephant"),
        ]
        .map(|(symbol, name)| (symbol.to_owned(), name.to_owned()))
        .to_vec();
        self.advance(
            |state| matches!(state, VerificationState::Ready { .. }),
            VerificationState::ShowingEmoji(emoji),
        )
    }

    /// The emoji match: the flow reads `Done`.
    ///
    /// # Errors
    /// [`FakeError::NoVerification`] unless emoji are showing.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn confirm_verification(&self) -> Result<VerificationState, FakeError> {
        self.advance(
            |state| matches!(state, VerificationState::ShowingEmoji(_)),
            VerificationState::Done,
        )
    }

    /// The emoji differ: the flow reads `Cancelled`.
    ///
    /// # Errors
    /// [`FakeError::NoVerification`] unless emoji are showing.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn mismatch_verification(&self) -> Result<VerificationState, FakeError> {
        self.advance(
            |state| matches!(state, VerificationState::ShowingEmoji(_)),
            VerificationState::Cancelled {
                reason: crate::CancelReason::Mismatch,
                by_us: true,
            },
        )
    }

    /// Cancel an unfinished flow.
    ///
    /// # Errors
    /// [`FakeError::NoVerification`] when no flow is running.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn cancel_verification(&self) -> Result<VerificationState, FakeError> {
        self.advance(
            |_| true,
            VerificationState::Cancelled {
                reason: crate::CancelReason::Pressed,
                by_us: true,
            },
        )
    }

    /// Turn on recovery and backup; returns the new recovery key, which `recover` then accepts
    /// (as does `passphrase`, when given).
    ///
    /// # Errors
    /// [`FakeError::BackupExists`] when recovery is already enabled.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn setup_recovery(&self, passphrase: Option<&str>) -> Result<String, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetupRecovery)?;
        Self::signed_in(&state, Operation::SetupRecovery)?;
        if state.status.recovery == RecoveryStatus::Enabled {
            return Err(FakeError::BackupExists);
        }
        let key = "EsTj fake 0000 1111 2222 3333 4444 5555 6666 7777 8888".to_owned();
        state.recovery_key = Some(key.clone());
        state.recovery_passphrase = passphrase.map(str::to_owned);
        state.status = EncryptionStatus {
            recovery: RecoveryStatus::Enabled,
            backup: BackupStatus::Enabled {
                saved: Some(1),
                left: Some(0),
            },
            older_history: OlderHistory::Available,
        };
        Ok(key)
    }

    /// Replace the recovery key; `recover` then takes the new one and no longer the old.
    ///
    /// # Errors
    /// [`FakeError`] when scripted, or nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn change_recovery_key(&self, passphrase: Option<&str>) -> Result<String, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ChangeRecoveryKey)?;
        Self::signed_in(&state, Operation::ChangeRecoveryKey)?;
        let key = "EsTj changed 1111 2222 3333 4444 5555 6666 7777 8888".to_owned();
        state.recovery_key = Some(key.clone());
        state.recovery_passphrase = passphrase.map(str::to_owned);
        drop(state);
        Ok(key)
    }

    /// Whether `key` is the recovery key or its passphrase.
    ///
    /// # Errors
    /// [`FakeError`] when scripted, or nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn check_recovery_key(&self, key: &str) -> Result<bool, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::CheckRecoveryKey)?;
        Self::signed_in(&state, Operation::CheckRecoveryKey)?;
        Ok(state.recovery_key.as_deref() == Some(key)
            || state.recovery_passphrase.as_deref() == Some(key))
    }

    /// Write a stand-in for the room keys to `path`. It does not hold the passphrase. The
    /// session has one key in each room, so an export of `room` counts one.
    ///
    /// # Errors
    /// [`FakeError`] when scripted, or nobody is signed in.
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn export_room_keys(
        &self,
        path: &std::path::Path,
        _passphrase: &str,
        room: Option<&str>,
    ) -> Result<usize, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ExportRoomKeys)?;
        Self::signed_in(&state, Operation::ExportRoomKeys)?;
        let keys = state
            .rooms
            .iter()
            .filter(|known| room.is_none_or(|room| known.room_id == room))
            .count();
        drop(state);
        std::fs::write(path, "-----BEGIN MEGOLM SESSION DATA-----\n").map_err(|error| {
            FakeError::Scripted {
                operation: Operation::ExportRoomKeys,
                message: error.to_string(),
            }
        })?;
        // An account without rooms still has the keys of those it left.
        Ok(if room.is_none() { keys.max(1) } else { keys })
    }
}

impl FakeClient {
    /// Read an export [`Self::export_room_keys`] wrote, and count its keys: the new ones, and
    /// all of them. It has one, which is always new.
    ///
    /// # Errors
    /// The failure a test asked for, or that nobody is signed in.
    pub fn import_room_keys(&self) -> Result<(usize, usize), FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ImportRoomKeys)?;
        Self::signed_in(&state, Operation::ImportRoomKeys)?;
        drop(state);
        Ok((1, 1))
    }
}

fn toggle_own_reaction(reactions: &mut Vec<Reaction>, key: &str) {
    let Some(reaction) = reactions.iter_mut().find(|reaction| reaction.key == key) else {
        reactions.push(Reaction {
            key: key.to_owned(),
            count: 1,
            mine: true,
            others: Vec::new(),
        });
        return;
    };
    if reaction.mine {
        reaction.count = reaction.count.saturating_sub(1);
        reaction.mine = false;
    } else {
        reaction.count = reaction.count.saturating_add(1);
        reaction.mine = true;
    }
    reactions.retain(|reaction| reaction.count > 0);
}

fn thread_message(event: &EventItem) -> ThreadMessage {
    ThreadMessage {
        sender: event.sender.clone(),
        content: event.content.clone(),
        decryption: event.decryption.clone(),
        sent_ms: event.timestamp_ms,
    }
}

/// What `event_id` of `room_id` says, when it is a text in the room's timeline or history.
fn said_in(state: &State, room_id: &str, event_id: &str) -> Option<PinnedWords> {
    [&state.history, &state.timelines]
        .into_iter()
        .filter_map(|items| items.get(room_id))
        .flatten()
        .filter_map(|item| match &item.body {
            ItemBody::Event(event) => Some(event.as_ref()),
            _ => None,
        })
        .find(|event| remote_id(event).is_some_and(|id| id == event_id))
        .and_then(|event| match &event.content {
            ItemContent::Text { body } => Some(PinnedWords {
                sender: event.sender.clone(),
                text: body.clone(),
                decryption: event.decryption.clone(),
            }),
            _ => None,
        })
}

/// The picture or file `item` came with.
fn file_in(item: &TimelineItem) -> Option<SentFile> {
    let ItemBody::Event(event) = &item.body else {
        return None;
    };
    if !crate::room_files::is_file(&event.content) {
        return None;
    }
    Some(SentFile {
        event_id: remote_id(event)?.to_owned(),
        sender: event.sender.clone(),
        timestamp_ms: event.timestamp_ms,
        content: event.content.clone(),
        decryption: event.decryption.clone(),
    })
}

fn remote_id(event: &EventItem) -> Option<&str> {
    match &event.event_ref {
        EventRef::Remote { event_id } => Some(event_id),
        EventRef::LocalEcho { .. } => None,
    }
}
