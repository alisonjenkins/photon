//! [`ClientPort`](super::ClientPort) over `photon-client`'s in-memory `FakeClient`, for headless UI tests.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use photon_client::fake::{FakeClient, FakeError, FakeSession};
use photon_client::{
    EncryptionStatus, EventRef, ItemBody, ListDiff, Media, MediaSize, NewRoom, RecoveryKey,
    RoomMember, RoomSummary, SyncStatus, TimelineItem, VerificationState,
};
use photon_platform::BoxFuture;

use super::{
    AccountInfo, ClientPortError, OpenedAt, OpenedRoom, OutgoingText, PasswordSignIn, SsoSignIn,
    ThreadUpdate, TimelineUpdate, TypingUpdate, VerificationCommand, VerificationUpdate,
};
mod calls;
pub use calls::{
    FAKE_CAMERAS, FAKE_MICROPHONES, FAKE_SHARE_AUDIO, FakeCallBuilder, FakeCallCommand,
};
mod open_gate;
mod profiles;
pub use open_gate::OpenGate;
mod devices;
mod direct_files;
mod drafts;
mod encryption;
mod identity_reset;
mod messages;
mod receipts;
mod rooms;
mod reminders;
mod scheduled;
mod saved;
mod search;
mod server_page;
mod session;
mod threads;
mod typing;

/// How many older items one [`paginate_back`](super::RoomsPort::paginate_back) reveals; small, so a test can page
/// more than once without much history.
const PAGE: u16 = 2;

/// A [`ClientPort`](super::ClientPort) that drives a [`FakeClient`]. Cheap to clone; clones share state, so a
/// test keeps one to script failures while the app holds another.
#[derive(Clone, Debug)]
pub struct FakePort {
    client: FakeClient,
    diffs: Arc<Mutex<VecDeque<Vec<ListDiff<RoomSummary>>>>>,
    timeline: Arc<Mutex<OpenTimeline>>,
    thread: Arc<Mutex<OpenThread>>,
    kept_thread: Arc<Mutex<OpenThread>>,
    verification: Arc<Mutex<VecDeque<VerificationUpdate>>>,
    sent: Arc<Mutex<Vec<OutgoingText>>>,
    /// The name of each request made of the port, oldest first.
    requests: Arc<Mutex<Vec<&'static str>>>,
    calls: Arc<Mutex<calls::FakeCalls>>,
    reacted: Arc<Mutex<VecDeque<photon_client::Reacted>>>,
    direct_files: Arc<Mutex<direct_files::FakeDirectFiles>>,
    removed: Arc<Mutex<VecDeque<photon_client::Removed>>>,
    other_news: Arc<Mutex<VecDeque<crate::places::OtherNews>>>,
    open_gate: OpenGate,
    /// The error the next recovery call returns instead of reaching the client.
    recovery_failure: Arc<Mutex<Option<ClientPortError>>>,
    /// The search index was cleared.
    index_cleared: Arc<std::sync::atomic::AtomicBool>,
}

/// The open room and the diffs not yet polled.
#[derive(Debug, Default)]
struct OpenTimeline {
    room_id: Option<String>,
    /// The event it was opened around, which makes it a window on the room's items that stays
    /// as it is until paged; `None` for the live timeline.
    around: Option<String>,
    /// The event the room was marked unread from when it was opened, until it is polled.
    unread_from: Option<String>,
    /// The items in that window, by their index in all of the room's.
    window: std::ops::Range<usize>,
    diffs: VecDeque<Vec<ListDiff<TimelineItem>>>,
}

/// The open thread, as its room and root event id, and the diffs not yet polled.
#[derive(Debug, Default)]
struct OpenThread {
    open: Option<(String, String)>,
    diffs: VecDeque<Vec<ListDiff<TimelineItem>>>,
}

impl FakePort {
    #[must_use]
    pub fn new(client: FakeClient) -> Self {
        Self {
            client,
            diffs: Arc::default(),
            timeline: Arc::default(),
            thread: Arc::default(),
            kept_thread: Arc::default(),
            verification: Arc::default(),
            sent: Arc::default(),
            requests: Arc::default(),
            calls: Arc::default(),
            reacted: Arc::default(),
            direct_files: Arc::default(),
            removed: Arc::default(),
            other_news: Arc::default(),
            open_gate: OpenGate::default(),
            recovery_failure: Arc::default(),
            index_cleared: Arc::default(),
        }
    }

    /// Hold every later [`open_room`](super::RoomsPort::open_room) until the returned gate
    /// answers it, so a test decides which open finishes first.
    #[must_use]
    pub fn hold_opens(&self) -> OpenGate {
        self.open_gate.hold();
        self.open_gate.clone()
    }

    /// The fake behind the port, to script failures or add rooms from a test.
    #[must_use]
    pub const fn client(&self) -> &FakeClient {
        &self.client
    }

    /// The name of each request the core made of this port (`sign_in_password`, `open_room`,
    /// ...), oldest first, logged when the request is made rather than when its future runs.
    /// Only the requests a GUI's action-coverage test checks are logged (spec 017 FR-005).
    #[must_use]
    pub fn requests(&self) -> Vec<&'static str> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// [`requests`](Self::requests), emptying the log for every clone.
    pub fn take_requests(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.requests.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn log_request(&self, name: &'static str) {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name);
    }

    /// Every text message asked of [`send_message`](super::ThreadsPort::send_message), oldest first, mentions and all.
    #[must_use]
    pub fn sent_messages(&self) -> Vec<OutgoingText> {
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Deliver `item`, an event someone else sent, as the next diff of `room_id`, as sync
    /// does when it arrives. Nothing happens unless that room is the open one.
    pub fn deliver(&self, room_id: &str, item: TimelineItem) {
        push_own_echo(&self.timeline, room_id, Some(item));
    }

    /// Report `rooms` as the whole room list, as sync does when a room's counts or membership
    /// change.
    pub fn report_rooms(&self, rooms: Vec<RoomSummary>) {
        self.diffs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(vec![ListDiff::Reset { values: rooms }]);
    }
}

fn account(session: FakeSession) -> AccountInfo {
    AccountInfo {
        user_id: session.user_id,
        session_id: session.session_id,
    }
}

/// Report `echo`, the item the fake appended for an own message or delivered from someone
/// else, as the next diff of `room_id`, when that room is still the open one.
fn push_own_echo(timeline: &Mutex<OpenTimeline>, room_id: &str, echo: Option<TimelineItem>) {
    let mut open = timeline.lock().unwrap_or_else(PoisonError::into_inner);
    if open.room_id.as_deref() == Some(room_id)
        && open.around.is_none()
        && let Some(value) = echo
    {
        open.diffs.push_back(vec![ListDiff::PushBack { value }]);
    }
}

/// The root of `thread`, when it is open and in the room `room_id`.
fn root_in(thread: &Mutex<OpenThread>, room_id: &str) -> Option<String> {
    let open = thread.lock().unwrap_or_else(PoisonError::into_inner).open.clone();
    open.filter(|(room, _)| room == room_id).map(|(_, root)| root)
}

/// The item of `items` that is the event `event_id`, as the change that puts it in its place.
fn changed_event(items: Vec<TimelineItem>, event_id: &str) -> Option<ListDiff<TimelineItem>> {
    let is_event = |item: &TimelineItem| {
        matches!(&item.body, ItemBody::Event(event)
            if matches!(&event.event_ref, EventRef::Remote { event_id: id } if id == event_id))
    };
    let (index, value) = items.into_iter().enumerate().find(|(_, item)| is_event(item))?;
    Some(ListDiff::Set { index, value })
}

fn map_error(operation: &'static str, error: FakeError) -> ClientPortError {
    match error {
        FakeError::Rejected => ClientPortError::BadCredentials,
        FakeError::NothingToRestore => ClientPortError::NoSavedSession,
        FakeError::SignedOut { .. } => ClientPortError::NotSignedIn,
        FakeError::UnknownRoom { room_id } => ClientPortError::UnknownRoom { room_id },
        FakeError::NotInvited => ClientPortError::NotInvited,
        FakeError::InvalidRecoveryKey => ClientPortError::InvalidRecoveryKey,
        FakeError::BackupExists => ClientPortError::BackupExists,
        FakeError::NoVerification => ClientPortError::NoVerification,
        FakeError::EditsLeft { .. } => ClientPortError::EditsLeft,
        FakeError::InvalidUserId { user_id } => ClientPortError::InvalidUserId { user_id },
        FakeError::OwnUserId => ClientPortError::OwnUserId,
        FakeError::NotDirect { room_id } => ClientPortError::NotDirect { room_id },
        other @ (FakeError::Scripted { .. }
        | FakeError::UnknownEvent { .. }
        | FakeError::NotEditable { .. }
        | FakeError::NotDeletable { .. }
        | FakeError::NotQueued { .. }
        | FakeError::UnknownMedia { .. }
        | FakeError::UnknownUser { .. }) => ClientPortError::Failed {
            operation,
            source: Box::new(other),
        },
    }
}

/// Report the whole room list again, as the real list does when a membership changes.
async fn report_room_list(
    client: &FakeClient,
    diffs: &Mutex<VecDeque<Vec<ListDiff<RoomSummary>>>>,
    operation: &'static str,
) -> Result<(), ClientPortError> {
    let values = client
        .room_list()
        .await
        .map_err(|error| map_error(operation, error))?;
    diffs
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(vec![ListDiff::Reset { values }]);
    Ok(())
}

impl FakePort {
    /// Report the event `event_id` again, as the real timelines that show it do when its
    /// reactions or text change.
    async fn report_event(
        &self,
        room_id: &str,
        event_id: &str,
        operation: &'static str,
    ) -> Result<(), ClientPortError> {
        let failed = |error| map_error(operation, error);
        let items = self.client.open_timeline(room_id).await.map_err(failed)?;
        {
            let mut open = self.timeline.lock().unwrap_or_else(PoisonError::into_inner);
            if open.room_id.as_deref() == Some(room_id) && open.around.is_none() {
                let changed = changed_event(items, event_id);
                open.diffs.extend(changed.map(|changed| vec![changed]));
            }
        }
        for thread in [&self.thread, &self.kept_thread] {
            let Some(root) = root_in(thread, room_id) else {
                continue;
            };
            let items = self.client.open_thread(room_id, &root).await.map_err(failed)?;
            let changed = changed_event(items, event_id);
            thread
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .diffs
                .extend(changed.map(|changed| vec![changed]));
        }
        Ok(())
    }

    /// Report every item of `room_id` again, and of its open threads, if they are open.
    async fn report_again(
        &self,
        room_id: &str,
        operation: &'static str,
    ) -> Result<(), ClientPortError> {
        let failed = |error| map_error(operation, error);
        let values = self.client.open_timeline(room_id).await.map_err(failed)?;
        {
            let mut open = self.timeline.lock().unwrap_or_else(PoisonError::into_inner);
            if open.room_id.as_deref() == Some(room_id) && open.around.is_none() {
                open.diffs.push_back(vec![ListDiff::Reset { values }]);
            }
        }
        for thread in [&self.thread, &self.kept_thread] {
            let Some(root) = root_in(thread, room_id) else {
                continue;
            };
            let values = self.client.open_thread(room_id, &root).await.map_err(failed)?;
            thread
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .diffs
                .push_back(vec![ListDiff::Reset { values }]);
        }
        Ok(())
    }

    fn push_thread_reply(&self, room_id: &str, root: &str, reply: Option<TimelineItem>) {
        let Some(value) = reply else {
            return;
        };
        for thread in [&self.thread, &self.kept_thread] {
            let mut thread = thread.lock().unwrap_or_else(PoisonError::into_inner);
            let is_open = thread
                .open
                .as_ref()
                .is_some_and(|(room, open_root)| room == room_id && open_root == root);
            if is_open {
                let value = value.clone();
                thread.diffs.push_back(vec![ListDiff::PushBack { value }]);
            }
        }
    }

    fn push_root_change(&self, room_id: &str, root: &str, items: &[TimelineItem]) {
        let mut open = self.timeline.lock().unwrap_or_else(PoisonError::into_inner);
        if open.room_id.as_deref() != Some(room_id) || open.around.is_some() {
            return;
        }
        let found = items.iter().enumerate().find(|(_, item)| {
            matches!(&item.body, ItemBody::Event(event)
                if matches!(&event.event_ref, EventRef::Remote { event_id } if event_id == root))
        });
        if let Some((index, value)) = found {
            open.diffs.push_back(vec![ListDiff::Set {
                index,
                value: value.clone(),
            }]);
        }
    }

    fn push_verification(&self, update: VerificationUpdate) {
        self.verification
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(update);
    }
}
