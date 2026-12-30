//! The sync service and the live room list.
//!
//! [`SyncHandle`] owns the SDK's `SyncService`. [`SyncHandle::room_list`] returns the room
//! list as [`ListUpdates`] of [`RoomSummary`]: the first batch is a `Reset`, later batches are
//! the SDK's own diffs (ordering and filtering are the SDK's). The app polls both the diffs
//! and [`SyncHandle::status`] from its frame loop; nothing here blocks.

use std::sync::Arc;

use matrix_sdk::StateStoreExt as _;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomId, OwnedUserId, RoomId, UserId};
use matrix_sdk::sync::RoomUpdates;
use matrix_sdk::{CallIntentConsensus, Client, Room, RoomState};
use matrix_sdk_ui::eyeball_im::Vector;
use matrix_sdk_ui::sync_service::{State, SyncService};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, watch};

use crate::call_members::gone_among;
use crate::listed_calls::ListedCalls;
use crate::room_marks::is_space_order;
use crate::{CallIntent, CorrelationId, ListDiff, ListUpdates, Media, RoomMarks, SyncError};

/// Wakes when the sync status changes; named so callers need no tokio of their own.
pub type SyncStatusReceiver = watch::Receiver<SyncStatus>;

/// Where the sync loop stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Idle,
    Running,
    /// The server cannot be reached; the service retries by itself.
    Offline,
    Error {
        message: String,
    },
}

/// Map the SDK's sync state. `Terminated` is a clean stop, so it reads as `Idle`.
#[must_use]
pub fn map_sync_state(state: &State) -> SyncStatus {
    match state {
        State::Idle | State::Terminated => SyncStatus::Idle,
        State::Running => SyncStatus::Running,
        State::Offline => SyncStatus::Offline,
        State::Error(error) => SyncStatus::Error {
            message: error.to_string(),
        },
    }
}

/// How the user relates to a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Membership {
    Joined,
    Invited,
    Left,
}

/// Map the SDK's room state. A ban is a leave, and so is a request to join: the account is not in
/// that room, and has no invite to accept until somebody answers.
#[must_use]
pub const fn map_membership(state: RoomState) -> Membership {
    match state {
        RoomState::Joined => Membership::Joined,
        RoomState::Invited => Membership::Invited,
        RoomState::Knocked | RoomState::Left | RoomState::Banned => Membership::Left,
    }
}

/// Unread counts of one room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnreadCounts {
    /// Messages since the user's read receipt, whether or not they notify: a room set to
    /// mentions only still has something new to read.
    pub messages: u64,
    /// Messages the user's push rules notify for.
    pub notifications: u64,
    /// Messages that mention the user (or match a highlight keyword).
    pub highlights: u64,
}

/// The counts the homeserver sends with each sync. It cannot read encrypted messages, so in
/// an encrypted room it never sees a mention.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServerCounts {
    pub notifications: u64,
    pub highlights: u64,
}

/// The counts the SDK works out from the decrypted events and the user's read receipt and
/// push rules. Zero until it has seen the room's events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientCounts {
    pub messages: u64,
    pub notifications: u64,
    pub mentions: u64,
}

impl UnreadCounts {
    /// One room's counts from both sources: each is the larger, since the server misses the
    /// mentions in encrypted rooms and the client misses what it has not loaded yet.
    #[must_use]
    pub fn merged(server: ServerCounts, client: ClientCounts) -> Self {
        let notifications = server.notifications.max(client.notifications);
        Self {
            messages: client.messages.max(notifications),
            notifications,
            highlights: server.highlights.max(client.mentions),
        }
    }

    /// There is something the user has not read.
    #[must_use]
    pub const fn is_unread(&self) -> bool {
        self.messages > 0 || self.notifications > 0 || self.highlights > 0
    }
}

/// What a room is for: a conversation, a one-to-one chat, or a space grouping other rooms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RoomKind {
    #[default]
    Room,
    /// Listed in the user's `m.direct` account data.
    Direct,
    /// A space (`m.room.create` type `m.space`). `children` are the room ids of its current
    /// `m.space.child` events, in state-key order; subspaces are among them.
    Space { children: Vec<String> },
}

/// What the signed-in account may do in a room, from the room's power levels.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent permission, not a state"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoomPowers {
    /// May kick and ban people.
    pub moderate: bool,
    /// May change the room's name and topic.
    pub edit_room: bool,
    /// May delete other people's messages.
    pub redact_others: bool,
    /// May mention `@room`, which notifies everyone in it.
    pub notify_room: bool,
}

/// The rooms before and after this one, when it was upgraded or came from an upgrade.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomVersions {
    /// The id of the room this one says it replaced.
    pub before: Option<String>,
    /// The id of the room this one says took its place.
    pub after: Option<String>,
}

impl RoomVersions {
    fn of(room: &Room) -> Self {
        Self {
            before: room.predecessor_room().map(|old| old.room_id.to_string()),
            after: room.successor_room().map(|new| new.room_id.to_string()),
        }
    }
}

/// One row of the room list. The key is `room_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomSummary {
    pub room_id: String,
    pub display_name: String,
    pub encrypted: bool,
    pub unread: UnreadCounts,
    pub membership: Membership,
    pub kind: RoomKind,
    /// What the room is about (`m.room.topic`), if it says so.
    pub topic: Option<String>,
    /// The room's picture (`m.room.avatar`), if it has one.
    pub avatar: Option<Media>,
    /// The people in the room's call, once each however many devices they joined with, this
    /// account included. Empty when no call is going.
    pub call: Vec<CallMember>,
    /// What the call is for, when the people in it who say so agree.
    pub call_intent: CallIntent,
    pub powers: RoomPowers,
    /// Anyone can join it.
    pub public: bool,
    /// What the account has set about the room for itself.
    pub marks: RoomMarks,
    pub versions: RoomVersions,
}

/// One person in a room's call, as the room's member list knows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallMember {
    pub user_id: String,
    pub display_name: Option<String>,
    pub avatar: Option<Media>,
}

impl RoomSummary {
    /// Build a summary from the parts the SDK exposes. A room with no computed name yet shows
    /// its id, so a row is never blank.
    #[must_use]
    pub fn from_parts(
        room_id: &str,
        display_name: Option<String>,
        encrypted: bool,
        unread: UnreadCounts,
        state: RoomState,
    ) -> Self {
        Self {
            room_id: room_id.to_owned(),
            display_name: display_name.unwrap_or_else(|| room_id.to_owned()),
            encrypted,
            unread,
            membership: map_membership(state),
            kind: RoomKind::Room,
            topic: None,
            avatar: None,
            call: Vec::new(),
            call_intent: CallIntent::Unspecified,
            powers: RoomPowers::default(),
            public: false,
            marks: RoomMarks::default(),
            versions: RoomVersions::default(),
        }
    }

    /// Summarise `room` from the SDK's store. Only a space reads more state: its children.
    pub async fn from_room(room: &Room) -> Self {
        let counts = room.unread_notification_counts();
        let kind = if room.is_space() {
            RoomKind::Space {
                children: space_children(room).await,
            }
        } else if room.direct_targets_length() > 0 {
            RoomKind::Direct
        } else {
            RoomKind::Room
        };
        let summary = Self::from_parts(
            room.room_id().as_str(),
            room.cached_display_name().map(|name| name.to_string()),
            room.encryption_state().is_encrypted(),
            UnreadCounts::merged(
                ServerCounts {
                    notifications: counts.notification_count,
                    highlights: counts.highlight_count,
                },
                ClientCounts {
                    messages: room.num_unread_messages(),
                    notifications: room.num_unread_notifications(),
                    mentions: room.num_unread_mentions(),
                },
            ),
            room.state(),
        );
        let avatar = match room.avatar_url() {
            Some(url) => Some(url),
            None if kind == RoomKind::Direct => partner_avatar(room).await,
            None => None,
        }
        .map(|url| Media::new(MediaSource::Plain(url), None));
        Self {
            kind,
            topic: room.topic(),
            avatar,
            call: call_members(room).await,
            call_intent: call_intent(&room.active_room_call_consensus_intent()),
            powers: room_powers(room).await,
            public: room.is_public().unwrap_or_default(),
            marks: RoomMarks::of(room).await,
            versions: RoomVersions::of(room),
            ..summary
        }
    }
}

/// What the account may do in `room`. A room whose power levels are not stored yet gets the
/// defaults the SDK assumes.
async fn room_powers(room: &Room) -> RoomPowers {
    powers_from(&room.power_levels_or_default().await, room.own_user_id())
}

fn powers_from(levels: &RoomPowerLevels, me: &UserId) -> RoomPowers {
    RoomPowers {
        moderate: levels.user_can_kick(me) && levels.user_can_ban(me),
        edit_room: levels.user_can_send_state(me, StateEventType::RoomName)
            && levels.user_can_send_state(me, StateEventType::RoomTopic),
        redact_others: levels.user_can_redact_event_of_other(me),
        notify_room: levels.user_can_trigger_room_notification(me),
    }
}

/// What a call is for, by what the people in it advertise.
const fn call_intent(consensus: &CallIntentConsensus) -> CallIntent {
    match consensus {
        CallIntentConsensus::Full(intent) | CallIntentConsensus::Partial { intent, .. } => {
            crate::timeline::map_call_intent(Some(intent))
        }
        CallIntentConsensus::None => CallIntent::Unspecified,
    }
}

/// The people in `room`'s call, once each, in the order the call lists them. Names and
/// pictures come from the stored member list; someone not in it yet shows by id. Someone known to
/// have left the room is not in its call, though the membership they left behind still stands.
async fn call_members(room: &Room) -> Vec<CallMember> {
    let mut seen = std::collections::HashSet::new();
    let by_state = room.active_room_call_participants();
    let people: Vec<OwnedUserId> = by_state
        .into_iter()
        .chain(crate::sticky_members::people(room))
        .filter(|user_id| seen.insert(user_id.clone()))
        .collect();
    let gone = gone_among(room, &people).await;
    let mut members = Vec::new();
    for user_id in people {
        if !gone.contains(user_id.as_str()) {
            members.push(call_member(room, &user_id).await);
        }
    }
    members
}

/// `user_id` as `room`'s stored member list knows them; someone not in it yet has only an id.
pub async fn call_member(room: &Room, user_id: &UserId) -> CallMember {
    let member = room
        .get_member_no_sync(user_id)
        .await
        .unwrap_or_else(|error| {
            tracing::debug!(%error, "cannot read a call member");
            None
        });
    CallMember {
        user_id: user_id.to_string(),
        display_name: member
            .as_ref()
            .and_then(|member| member.display_name().map(ToOwned::to_owned)),
        avatar: member
            .as_ref()
            .and_then(|member| member.avatar_url())
            .map(|url| Media::new(MediaSource::Plain(url.to_owned()), None)),
    }
}

/// The picture of the first person a direct message is with, for a DM with none of its own. A bot
/// that keeps the room going, such as a bridge's, is not that person.
/// A store failure gives none and a debug line.
async fn partner_avatar(room: &Room) -> Option<OwnedMxcUri> {
    let bots = room.service_members().unwrap_or_default();
    for target in room.direct_targets() {
        let Some(user_id) = target.as_user_id().filter(|id| !bots.contains(*id)) else {
            continue;
        };
        match member_picture(room, user_id).await {
            Ok(Some(picture)) => return picture,
            Ok(None) => {}
            Err(error) => tracing::debug!(%error, "cannot read a direct message partner"),
        }
    }
    None
}

/// The picture of `user_id` in `room`: `None` for someone the stored member list does not have,
/// `Some(None)` for a member without one. This is what the SDK's `RoomMember` gives, which also
/// reads the room's power levels, everyone's names and the ignored people to build one.
async fn member_picture(
    room: &Room,
    user_id: &UserId,
) -> matrix_sdk::Result<Option<Option<OwnedMxcUri>>> {
    let client = room.client();
    let store = client.state_store();
    let Some(member) = store.get_member_event(room.room_id(), user_id).await? else {
        return Ok(None);
    };
    let picture = match store.get_profile(room.room_id(), user_id).await? {
        Some(profile) => profile.content.avatar_url,
        None => member.deserialize()?.avatar_url().map(ToOwned::to_owned),
    };
    Ok(Some(picture))
}

/// The room ids of `space`'s current children. A child event with an empty `via` has been
/// removed (spec, `m.space.child`). A store failure gives no children and a warning.
async fn space_children(space: &Room) -> Vec<String> {
    use matrix_sdk::deserialized_responses::SyncOrStrippedState;
    use matrix_sdk::ruma::events::SyncStateEvent;
    use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;

    let events = match space
        .get_state_events_static::<SpaceChildEventContent>()
        .await
    {
        Ok(events) => events,
        Err(error) => {
            tracing::warn!(%error, "cannot read a space's children");
            return Vec::new();
        }
    };
    let mut children: Vec<String> = events
        .into_iter()
        .filter_map(|raw| match raw.deserialize().ok()? {
            SyncOrStrippedState::Sync(SyncStateEvent::Original(event))
                if !event.content.via.is_empty() =>
            {
                Some(event.state_key.to_string())
            }
            SyncOrStrippedState::Stripped(event)
                if event
                    .content
                    .via
                    .as_ref()
                    .is_some_and(|via| !via.is_empty()) =>
            {
                Some(event.state_key.to_string())
            }
            _ => None,
        })
        .collect();
    children.sort();
    children
}

/// The running sync service of one client.
pub struct SyncHandle {
    client: Client,
    service: Arc<SyncService>,
    status: watch::Receiver<SyncStatus>,
    session_id: CorrelationId,
    _status_task: TaskGuard,
    /// Sends that failed while the homeserver was away go out again once sync is back.
    _send_queue: crate::SendQueueWatch,
    _unsigned_devices: crate::UnsignedDevices,
}

impl std::fmt::Debug for SyncHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncHandle")
            .field("session_id", &self.session_id)
            .field("status", &*self.status.borrow())
            .finish_non_exhaustive()
    }
}

impl SyncHandle {
    /// Build the sync service for `client`, whose spans carry `session_id`, in offline mode so a lost connection is a state and
    /// not an error. Call [`Self::start`] to begin syncing.
    ///
    /// # Errors
    /// Returns [`SyncError::Build`] when the SDK cannot build the service.
    #[tracing::instrument(name = "sync.build", skip_all, fields(session_id = %session_id))]
    pub async fn new(client: Client, session_id: &CorrelationId) -> Result<Self, SyncError> {
        let service = SyncService::builder(client.clone())
            .with_offline_mode()
            .build()
            .await
            .map_err(|source| SyncError::Build { source })?;
        #[cfg_attr(
            target_arch = "wasm32",
            allow(
                clippy::arc_with_non_send_sync,
                reason = "the SDK type is !Send on wasm32, where the pump runs on the one browser thread"
            )
        )]
        let service = Arc::new(service);
        // Subscribed here, before `start` can run: a subscriber made inside the task could
        // miss `Running` and leave the status saying `Idle` for the whole session.
        let subscriber = service.state();
        let (tx, status) = watch::channel(map_sync_state(&subscriber.get()));
        let task = spawn_guarded(forward_sync_state(subscriber, tx));
        let send_queue = crate::SendQueueWatch::start(&client, status.clone(), session_id);
        let unsigned_devices = crate::UnsignedDevices::allow(&client);
        Ok(Self {
            client,
            service,
            status,
            session_id: session_id.clone(),
            _status_task: task,
            _send_queue: send_queue,
            _unsigned_devices: unsigned_devices,
        })
    }

    /// Start syncing. Idempotent.
    #[tracing::instrument(name = "sync.start", skip_all, fields(session_id = %self.session_id))]
    pub async fn start(&self) {
        self.service.start().await;
    }

    /// Stop and start again: drops the requests in flight, which after a network change may
    /// sit on a dead connection until they time out, and syncs over the new network at once.
    #[tracing::instrument(name = "sync.restart", skip_all, fields(session_id = %self.session_id))]
    pub async fn restart(&self) {
        self.service.stop().await;
        self.service.start().await;
    }

    /// Stop syncing. Idempotent.
    #[tracing::instrument(name = "sync.stop", skip_all, fields(session_id = %self.session_id))]
    pub async fn stop(&self) {
        self.service.stop().await;
    }

    /// The current status. Never blocks.
    #[must_use]
    pub fn status(&self) -> SyncStatus {
        self.status.borrow().clone()
    }

    /// A receiver that wakes when the status changes, for callers that prefer `changed()`.
    #[must_use]
    pub fn status_receiver(&self) -> SyncStatusReceiver {
        self.status.clone()
    }

    /// Ask the server for the live timelines of `room_ids`, and of no other room. The room list
    /// only fetches the latest event of each room, so a room on show needs its own subscription
    /// to receive every new message. Idempotent.
    ///
    /// # Errors
    /// Returns [`SyncError::InvalidRoomId`] when one of `room_ids` is not a room id.
    #[tracing::instrument(name = "room_list.subscribe_rooms", skip(self), fields(session_id = %self.session_id))]
    pub async fn subscribe_rooms(&self, room_ids: &[&str]) -> Result<(), SyncError> {
        let ids = room_ids
            .iter()
            .map(|room_id| {
                RoomId::parse(room_id).map_err(|source| SyncError::InvalidRoomId {
                    room_id: (*room_id).to_owned(),
                    source,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let ids: Vec<&RoomId> = ids.iter().map(|id| &**id).collect();
        self.service
            .room_list_service()
            .set_room_subscriptions(&ids)
            .await;
        Ok(())
    }

    /// Open the live room list: joined and invited rooms, in the SDK's order.
    ///
    /// # Errors
    /// Returns [`SyncError::RoomList`] when the SDK cannot open the list.
    #[tracing::instrument(name = "room_list.open", skip_all, fields(session_id = %self.session_id))]
    pub async fn room_list(&self) -> Result<RoomListUpdates, SyncError> {
        let list = self
            .service
            .room_list_service()
            .all_rooms()
            .await
            .map_err(|source| SyncError::RoomList { source })?;
        let (tx, rx) = mpsc::unbounded_channel();
        // From before the list is read, so no change falls in between.
        let changes = self.client.subscribe_to_all_room_updates();
        let task = spawn_guarded(forward_room_list(list, changes, tx));
        Ok(RoomListUpdates {
            updates: ListUpdates::new(rx),
            _task: task,
        })
    }
}

/// The live room list. Dropping it stops the background task.
#[derive(Debug)]
pub struct RoomListUpdates {
    pub updates: ListUpdates<RoomSummary>,
    _task: TaskGuard,
}

/// Rooms per page of the SDK's dynamic list. One page holds every room we expect to show; the
/// controller still pages beyond it.
const ROOM_PAGE_SIZE: usize = 500;

async fn forward_sync_state(
    subscriber: impl futures_util::Stream<Item = State>,
    tx: watch::Sender<SyncStatus>,
) {
    use futures_util::StreamExt as _;
    let mut subscriber = std::pin::pin!(subscriber);
    while let Some(state) = subscriber.next().await {
        let status = map_sync_state(&state);
        if let SyncStatus::Error { message } = &status {
            tracing::warn!(%message, "sync service failed");
        }
        if tx.send(status).is_err() {
            break;
        }
        // The watch channel registers no waker for the UI, so wake it here.
        photon_platform::ui_wake::request();
    }
}

async fn forward_room_list(
    list: matrix_sdk_ui::room_list_service::RoomList,
    changes: broadcast::Receiver<RoomUpdates>,
    tx: mpsc::UnboundedSender<Vec<ListDiff<RoomSummary>>>,
) {
    use futures_util::FutureExt as _;
    use futures_util::StreamExt as _;
    use matrix_sdk_ui::room_list_service::filters::new_filter_non_left;
    let (stream, controller) = list.entries_with_dynamic_adapters(ROOM_PAGE_SIZE);
    controller.set_filter(Box::new(new_filter_non_left()));
    let mut stream = std::pin::pin!(stream.fuse());
    let mut moved = std::pin::pin!(moved_spaces(changes).fuse());
    // The rooms as `tx` was told of them.
    let mut listed: Vector<Room> = Vector::new();
    let mut calls = ListedCalls::default();
    loop {
        let diffs = futures_util::select! {
            batch = stream.next() => {
                let Some(batch) = batch else { break };
                let mut diffs = Vec::with_capacity(batch.len());
                let mut touched = Vec::new();
                for diff in batch {
                    let diff =
                        diff.map(matrix_sdk_ui::room_list_service::RoomListItem::into_inner);
                    diff.clone().apply(&mut listed);
                    let _ = diff.clone().map(|room| touched.push(room.room_id().to_owned()));
                    diffs.push(diff);
                }
                // Before the rooms are read, so that no change to their calls falls in between.
                calls.follow(&listed);
                calls.time(&listed, &touched).await;
                // A sync after a while away changes many rooms at once.
                futures_util::stream::iter(diffs)
                    .map(summarise)
                    .buffered(SUMMARISED_AT_ONCE)
                    .collect()
                    .await
            }
            moved = moved.select_next_some() => again(&listed, &moved).await,
            touched = calls.changed().fuse() => {
                calls.time(&listed, &touched).await;
                again(&listed, &Moved::These(touched)).await
            }
        };
        if !diffs.is_empty() && tx.send(diffs).is_err() {
            break;
        }
    }
}

/// The rooms to read again: the spaces a sync gave a new order, or rooms whose call changed.
enum Moved {
    These(Vec<OwnedRoomId>),
    /// Too many syncs came at once to tell.
    Any,
}

/// The spaces that get a new order, sync by sync. The SDK's list says nothing of them: to it a
/// room is the same whatever the account notes about it, but for tags.
fn moved_spaces(
    changes: broadcast::Receiver<RoomUpdates>,
) -> impl futures_util::Stream<Item = Moved> {
    futures_util::stream::unfold(changes, |mut changes| async move {
        loop {
            let moved = match changes.recv().await {
                Ok(updates) => {
                    let ordered = updates.joined.into_iter().filter(|(_, update)| {
                        update.account_data.iter().any(is_space_order)
                    });
                    Moved::These(ordered.map(|(room, _)| room).collect())
                }
                Err(RecvError::Lagged(_)) => Moved::Any,
                Err(RecvError::Closed) => return None,
            };
            if !matches!(&moved, Moved::These(none) if none.is_empty()) {
                return Some((moved, changes));
            }
        }
    })
}

/// The rows of the `moved` rooms among `listed`, read again.
async fn again(listed: &Vector<Room>, moved: &Moved) -> Vec<ListDiff<RoomSummary>> {
    let mut diffs = Vec::new();
    for (index, room) in listed.iter().enumerate() {
        let read = match moved {
            Moved::These(rooms) => rooms.iter().any(|moved| moved == room.room_id()),
            Moved::Any => room.is_space(),
        };
        if read {
            let value = RoomSummary::from_room(room).await;
            diffs.push(ListDiff::Set { index, value });
        }
    }
    diffs
}

/// How many rooms are summarised at a time when many come at once, as at the start: enough to
/// keep each of the store's few connections busy ([`crate::STORE_CONNECTIONS`]).
const SUMMARISED_AT_ONCE: usize = 8;

/// One SDK diff of rooms as a diff of summaries. Awaits per room, since each reads the store.
async fn summarise(diff: matrix_sdk_ui::eyeball_im::VectorDiff<Room>) -> ListDiff<RoomSummary> {
    use matrix_sdk_ui::eyeball_im::VectorDiff;

    async fn all(rooms: impl IntoIterator<Item = Room>) -> Vec<RoomSummary> {
        use futures_util::StreamExt as _;
        futures_util::stream::iter(rooms)
            .map(|room| async move { RoomSummary::from_room(&room).await })
            .buffered(SUMMARISED_AT_ONCE)
            .collect()
            .await
    }
    match diff {
        VectorDiff::Append { values } => ListDiff::Append {
            values: all(values).await,
        },
        VectorDiff::Clear => ListDiff::Clear,
        VectorDiff::PushFront { value } => ListDiff::PushFront {
            value: RoomSummary::from_room(&value).await,
        },
        VectorDiff::PushBack { value } => ListDiff::PushBack {
            value: RoomSummary::from_room(&value).await,
        },
        VectorDiff::PopFront => ListDiff::PopFront,
        VectorDiff::PopBack => ListDiff::PopBack,
        VectorDiff::Insert { index, value } => ListDiff::Insert {
            index,
            value: RoomSummary::from_room(&value).await,
        },
        VectorDiff::Set { index, value } => ListDiff::Set {
            index,
            value: RoomSummary::from_room(&value).await,
        },
        VectorDiff::Remove { index } => ListDiff::Remove { index },
        VectorDiff::Truncate { length } => ListDiff::Truncate { length },
        VectorDiff::Reset { values } => ListDiff::Reset {
            values: all(values).await,
        },
    }
}

/// Aborts its task when dropped, so a handle going away stops its pump.
#[derive(Debug)]
pub struct TaskGuard(matrix_sdk::executor::JoinHandle<()>);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn spawn_guarded(future: impl std::future::Future<Output = ()> + Send + 'static) -> TaskGuard {
    TaskGuard(matrix_sdk::executor::spawn(future))
}

#[cfg(target_arch = "wasm32")]
pub fn spawn_guarded(future: impl std::future::Future<Output = ()> + 'static) -> TaskGuard {
    TaskGuard(matrix_sdk::executor::spawn(future))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, user_id};
    use std::time::Duration;

    fn levels(change: impl FnOnce(&mut RoomPowerLevelsEventContent)) -> RoomPowerLevels {
        let rules = AuthorizationRules::V10;
        let mut content = RoomPowerLevelsEventContent::new(&rules);
        change(&mut content);
        RoomPowerLevels::new(RoomPowerLevelsSource::Original(content), &rules, Vec::new())
    }

    #[test]
    fn a_default_member_may_not_delete_other_peoples_messages() {
        let powers = powers_from(&levels(|_| {}), user_id!("@alice:example.org"));
        assert!(!powers.redact_others);
    }

    #[test]
    fn a_moderator_may_delete_other_peoples_messages() {
        let alice = user_id!("@alice:example.org");
        let powers = powers_from(
            &levels(|content| {
                content.users.insert(alice.to_owned(), int!(50));
            }),
            alice,
        );
        assert!(powers.redact_others);
    }

    #[test]
    fn deleting_needs_the_rooms_own_redact_level() {
        let alice = user_id!("@alice:example.org");
        let raised = levels(|content| {
            content.users.insert(alice.to_owned(), int!(50));
            content.redact = int!(100);
        });
        assert!(!powers_from(&raised, alice).redact_others);
        let lowered = levels(|content| content.redact = int!(0));
        assert!(powers_from(&lowered, alice).redact_others);
    }

    #[test]
    fn notifying_the_room_needs_its_notification_level() {
        let alice = user_id!("@alice:example.org");
        assert!(!powers_from(&levels(|_| {}), alice).notify_room);
        let moderator = levels(|content| {
            content.users.insert(alice.to_owned(), int!(50));
        });
        assert!(powers_from(&moderator, alice).notify_room);
        let lowered = levels(|content| content.notifications.room = int!(0));
        assert!(powers_from(&lowered, alice).notify_room);
    }

    const WAIT: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn a_guarded_task_runs_and_stops_when_its_guard_drops() {
        let (tx, mut rx) = mpsc::unbounded_channel::<()>();
        let guard = spawn_guarded(async move {
            let _ = tx.send(());
            std::future::pending::<()>().await;
        });
        assert!(
            tokio::time::timeout(WAIT, rx.recv())
                .await
                .is_ok_and(|m| m.is_some()),
            "the task must run"
        );
        drop(guard);
        // Aborting the task drops the sender it holds, which closes the channel.
        assert!(
            tokio::time::timeout(WAIT, rx.recv())
                .await
                .is_ok_and(|m| m.is_none()),
            "dropping the guard must abort the task"
        );
    }
}
