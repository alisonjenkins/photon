//! The open thread, served through [`photon_api::timeline::TimelineApi::thread`].
//!
//! The service owns the thread's items: [`ThreadShared::pump`] drains the client's thread queue,
//! applies the diffs that belong to the open thread and publishes rows made by
//! [`crate::present`]. An open that outlives the thread it was for (the user closed it, opened
//! another or moved to another room) records nothing.

use std::sync::{Mutex, MutexGuard, PoisonError};

use photon_client::Media;
use photon_client::TimelineItem;
use photon_api::observable::ObservableList;
use photon_api::rooms::RoomRow;
use photon_api::timeline::{ThreadFailed, ThreadVm};
use photon_api::{EventId, Observable, RoomId};

use crate::client_port::{ClientPortError, ThreadUpdate, ThreadsPort};
use crate::hidden_emoji;
use crate::hidden_words::Covers;
use crate::hidden_words::HiddenWords;
use crate::link_names::LinkNames;
use crate::settings::sections::time::TimePrefs;
use crate::{present, request_ui_wake};

/// A thread: the room it is in and the event id of its root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRef {
    pub room: String,
    pub root: String,
}

#[derive(Debug, Default)]
struct State {
    /// Names one opening of a thread, so an open that outlives it (or opening the same thread
    /// again) does not write into the next.
    generation: u64,
    open: Option<ThreadRef>,
    items: Vec<TimelineItem>,
    loading: bool,
    failure: Option<ThreadFailed>,
    /// What links to rooms read as.
    names: LinkNames,
    /// What is hidden for a word in it.
    covers: Covers,
    /// The rows last published, so an unchanged message keeps its strings.
    rows: present::RowCache,
    /// How the rows tell the time.
    time: TimePrefs,
    /// The newest message that it was marked read up to.
    read_to: Option<EventId>,
}

/// A ticket for an open that is running: which opening of which thread it is for.
#[derive(Debug, Clone)]
pub struct Opening {
    thread: ThreadRef,
    generation: u64,
}

/// What the thread service shares with the futures it hands out.
#[derive(Debug)]
pub struct ThreadShared {
    vm: Observable<ThreadVm>,
    state: Mutex<State>,
}

impl Default for ThreadShared {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the view-model is published under the lock, so a stale snapshot never overwrites a newer one"
)]
impl ThreadShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(ThreadVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<ThreadVm> {
        &self.vm
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tell times as `prefs` say from now on, in the rows shown already too.
    pub fn use_time(&self, prefs: &TimePrefs) {
        let mut state = self.lock();
        if state.time != *prefs {
            state.time = prefs.clone();
            self.publish(&mut state);
        }
    }

    /// Hide messages with `words` from now on, among the rows shown already too.
    pub fn hide_words(&self, words: &HiddenWords) {
        let mut state = self.lock();
        if state.covers.hide(words) {
            state.rows.clear();
            self.publish(&mut state);
        }
    }

    /// Show names for the emoji `covers` says from now on, among the rows shown already too.
    pub fn cover_emoji(&self, covers: &hidden_emoji::Covers) {
        let mut state = self.lock();
        if state.covers.cover_emoji(covers) {
            self.publish(&mut state);
        }
    }

    /// Show the message `event`.
    pub fn uncover(&self, event: &EventId) {
        let mut state = self.lock();
        if state.covers.uncover(event) {
            self.publish(&mut state);
        }
    }

    fn publish(&self, state: &mut State) {
        let clock = state.time.clock();
        state.rows.set_clock(clock);
        let mut rows =
            present::told_rows(&state.items, &mut state.rows, &state.names, &state.covers);
        // Every row is in the thread already.
        for row in &mut rows {
            row.thread = None;
        }
        self.vm.publish(ThreadVm {
            room: state
                .open
                .as_ref()
                .map(|open| RoomId::new(open.room.as_str())),
            root: state
                .open
                .as_ref()
                .map(|open| EventId::new(open.root.as_str())),
            rows: rows.into(),
            loading: state.loading,
            failure: state.failure,
        });
    }

    /// The raw items of the open thread, for what has not moved behind the view-model yet.
    #[must_use]
    pub fn items(&self) -> Vec<TimelineItem> {
        self.lock().items.clone()
    }

    /// What `read` makes of the raw items of the open thread, without a copy of them.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&[TimelineItem]) -> T) -> T {
        read(&self.lock().items)
    }

    /// The media named `key` of a picture or file in the open thread. The room's own timeline
    /// leaves out what is in its threads.
    pub fn media_for(&self, key: &str) -> Option<Media> {
        crate::timeline::media_in(&self.lock().items, key)
    }

    /// The root of the open thread, when it is in `room` and has the event `event`.
    #[must_use]
    pub fn root_with(&self, room: &RoomId, event: &EventId) -> Option<EventId> {
        let state = self.lock();
        let open = state.open.as_ref().filter(|open| open.room == room.as_str())?;
        crate::timeline::has_event(&state.items, event).then(|| EventId::new(open.root.as_str()))
    }

    /// Start showing `thread`, in place of any open thread, while the client opens it.
    pub fn begin(&self, thread: ThreadRef) -> Opening {
        let mut state = self.lock();
        let generation = state.generation.saturating_add(1);
        let redact_others = state.rows.redact_others();
        *state = State {
            generation,
            open: Some(thread.clone()),
            loading: true,
            names: std::mem::take(&mut state.names),
            time: std::mem::take(&mut state.time),
            covers: std::mem::take(&mut state.covers),
            ..State::default()
        };
        state.rows.set_redact_others(redact_others);
        self.publish(&mut state);
        Opening { thread, generation }
    }

    /// Record how `opening` ended, if its thread is still the one open.
    ///
    /// # Errors
    ///
    /// [`ThreadFailed::Failed`] when the client refused, whether or not the thread is still
    /// open.
    pub fn opened(
        &self,
        opening: &Opening,
        result: Result<(), ClientPortError>,
    ) -> Result<(), ThreadFailed> {
        let error = match result {
            // `Superseded`: the same thread asked for again, and the client keeps the later open.
            Ok(()) | Err(ClientPortError::Superseded) => return Ok(()),
            Err(error) => error,
        };
        let Opening { thread, generation } = opening;
        tracing::warn!(room_id = %thread.room, root = %thread.root, %error, cause = ?std::error::Error::source(&error), "thread not opened");
        let mut state = self.lock();
        if state.generation == *generation {
            state.loading = false;
            state.failure = Some(ThreadFailed::Failed);
            self.publish(&mut state);
        }
        Err(ThreadFailed::Failed)
    }

    /// Stop showing the open thread, if any. An open still running then records nothing.
    pub fn close(&self) {
        let mut state = self.lock();
        if state.open.is_none() {
            return;
        }
        let generation = state.generation.saturating_add(1);
        let redact_others = state.rows.redact_others();
        *state = State {
            generation,
            time: std::mem::take(&mut state.time),
            covers: std::mem::take(&mut state.covers),
            ..State::default()
        };
        state.rows.set_redact_others(redact_others);
        self.publish(&mut state);
    }

    /// Hand the open thread, with its messages, to `other` in place of what it shows, and show
    /// none here. False, and nothing changed, while it has no messages yet.
    pub fn move_to(&self, other: &Self) -> bool {
        let mut state = self.lock();
        if state.open.is_none() || state.loading {
            return false;
        }
        let generation = state.generation.saturating_add(1);
        let left = State {
            generation,
            time: state.time.clone(),
            covers: state.covers.clone(),
            ..State::default()
        };
        let mut moved = std::mem::replace(&mut *state, left);
        state.rows.set_redact_others(moved.rows.redact_others());
        self.publish(&mut state);
        drop(state);
        let mut kept = other.lock();
        moved.generation = kept.generation.saturating_add(1);
        *kept = moved;
        other.publish(&mut kept);
        true
    }

    /// The room of the open thread.
    pub(crate) fn room(&self) -> Option<String> {
        self.lock().open.as_ref().map(|open| open.room.clone())
    }

    /// Stop showing the open thread, if it is in `room`.
    pub(crate) fn close_room(&self, room: &RoomId) {
        if self.room().as_deref() == Some(room.as_str()) {
            self.close();
        }
    }

    /// Name the links to the rooms of `list`. The rows are published again when a name changes.
    pub fn name_links(&self, list: &ObservableList<RoomRow>) {
        let mut state = self.lock();
        if state.names.update(list) {
            state.rows.clear();
            self.publish(&mut state);
        }
    }

    /// Whether the account may delete other people's messages in the thread's room. Rows are
    /// built again, and published if they differ, when this changes.
    pub fn set_redact_others(&self, redact_others: bool) {
        let mut state = self.lock();
        if state.rows.redact_others() != redact_others {
            state.rows.set_redact_others(redact_others);
            self.publish(&mut state);
        }
    }

    /// The user sees the open thread. What to mark read, unless it was up to this message.
    pub fn begin_reading(&self) -> Option<ThreadRef> {
        let mut state = self.lock();
        let thread = state.open.clone().filter(|_| !state.loading)?;
        let newest = crate::timeline::latest_remote_event(&state.items).map(EventId::new)?;
        if state.read_to.as_ref() == Some(&newest) {
            return None;
        }
        state.read_to = Some(newest);
        Some(thread)
    }

    /// Apply what the client has queued for the open thread. Updates for any other thread are
    /// dropped.
    pub fn pump(&self, port: &impl ThreadsPort) {
        self.apply(|| port.poll_thread());
    }

    /// As [`Self::pump`], for the thread the client keeps whichever room is open.
    pub fn pump_kept(&self, port: &impl ThreadsPort) {
        self.apply(|| port.poll_kept_thread());
    }

    fn apply(&self, next: impl Fn() -> Option<ThreadUpdate>) {
        let mut state = self.lock();
        let mut changed = false;
        while let Some(update) = next() {
            let state = &mut *state;
            let current = state
                .open
                .as_ref()
                .is_some_and(|open| (&open.room, &open.root) == (&update.room_id, &update.root));
            if !current {
                continue;
            }
            changed = true;
            state.loading = false;
            if let Err(error) = state.rows.apply(&mut state.items, update.diffs) {
                tracing::warn!(%error, room_id = %update.room_id, root = %update.root, "thread diff did not fit; the thread may be stale");
                state.failure = Some(ThreadFailed::OutOfSync);
            }
        }
        if changed {
            self.publish(&mut state);
        }
    }
}
