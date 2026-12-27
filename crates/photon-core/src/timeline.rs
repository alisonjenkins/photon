//! The open room's timeline, history, read receipts and typing, served through
//! [`photon_api::timeline::TimelineApi`].
//!
//! The service owns the room's items: it drains the client's timeline and typing queues in
//! [`TimelineShared::pump`], applies the diffs and publishes rows made by [`crate::present`].
//! The futures it hands out record their outcome here, so a GUI keeps no state of its own
//! about a request that is running or a receipt that failed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_client::{
    EventRef, ItemBody, ItemContent, ListDiff, Media, Mention,
    MentionTarget as ClientMentionTarget, TimelineItem,
};
use photon_api::capabilities::{CanEdit, CanRedact};
use photon_api::drafts::MentionTarget;
use crate::link_names::LinkNames;
use crate::links::room_link;
use crate::links::server_of;
use photon_api::jump::Jump;
use photon_api::jump::Past;
use photon_api::observable::ObservableList;
use photon_api::rooms::RoomRow;
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_api::timeline::{
    EditFailed, FileToSend, MarkRead, MessageStyle, NoticeFold, OutgoingMessage, OutgoingStatus,
    SendFileFailed, ThreadFailed, ThreadVm, TimelineApi, TimelineError, TimelineFailure, TimelineRow,
    TimelineVm,
};
use photon_api::{DraftId, EventId, Millis, Observable, RoomId, UnsentId, UserId};
use tracing::Instrument;

mod hold;
mod jump;
pub use jump::Asked;
pub use jump::Jumping;
pub use jump::has_event;

use crate::client_port::{
    ClientPortError, MessagesPort, OutgoingFile, OutgoingText, ReceiptsPort, ThreadsPort,
    TimelineUpdate, TypingPort, TypingUpdate,
};
use crate::hidden_emoji;
use crate::hidden_words::Covers;
use crate::hidden_words::HiddenWords;
use crate::present::HiddenNotices;
use crate::photo_details::without_details;
use crate::poster::with_poster;
use crate::sent_details;
use crate::settings::sections::privacy::PrivacyPrefs;
use crate::settings::sections::time::TimePrefs;
use crate::thread::ThreadRef;
use crate::unread::{self, Anchor};
use crate::{Core, present, request_ui_wake};

/// The wait before the first retry of a failed receipt; each later one doubles it, up to
/// [`MAX_RETRY_DELAY`].
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(1);

/// The longest wait between two tries: a homeserver that stays down is asked once a minute.
const MAX_RETRY_DELAY: Duration = Duration::from_mins(1);

/// How many pages of older history in a row may bring nothing to show (only hidden events)
/// before the load counts as failed, so a homeserver that never gets anywhere is not asked for
/// ever.
const MAX_EMPTY_PAGES: u8 = 50;

/// How long to wait after `failures` failed receipts in a row (counted from 0).
#[must_use]
pub fn retry_delay(failures: u32) -> Duration {
    1_u32
        .checked_shl(failures)
        .and_then(|factor| FIRST_RETRY_DELAY.checked_mul(factor))
        .map_or(MAX_RETRY_DELAY, |delay| delay.min(MAX_RETRY_DELAY))
}

/// The media named `key` of a picture or file among `items`.
#[must_use]
pub fn media_in(items: &[TimelineItem], key: &str) -> Option<Media> {
    items.iter().find_map(|item| match &item.body {
        ItemBody::Event(event) => match &event.content {
            ItemContent::Image { media, .. }
            | ItemContent::Sticker { media, .. }
            | ItemContent::Voice { media, .. }
            | ItemContent::Audio { media, .. }
            | ItemContent::Video { media, .. }
            | ItemContent::File { media, .. }
                if media.key() == key =>
            {
                Some(media.clone())
            }
            _ => None,
        },
        _ => None,
    })
}

/// The event id of the newest event in `items` that the homeserver knows about.
#[must_use]
pub fn latest_remote_event(items: &[TimelineItem]) -> Option<&str> {
    items.iter().rev().find_map(|item| match &item.body {
        ItemBody::Event(event) => match &event.event_ref {
            EventRef::Remote { event_id } => Some(event_id.as_str()),
            EventRef::LocalEcho { .. } => None,
        },
        _ => None,
    })
}

/// Text that names an event: `$id`.
#[must_use]
pub fn parse_event_id(text: &str) -> Option<EventId> {
    text.strip_prefix('$')
        .is_some_and(|id| !id.is_empty())
        .then(|| EventId::new(text))
}

/// Text that names a user: `@local:server`.
#[must_use]
pub fn parse_user_id(text: &str) -> Option<UserId> {
    text.strip_prefix('@')
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(local, server)| !local.is_empty() && !server.is_empty())
        .then(|| UserId::new(text))
}

/// Where marking the open room read stands.
#[derive(Debug, Default)]
struct Receipt {
    /// The latest event the homeserver took a receipt for. A failed receipt is not recorded
    /// here: it is sent again after a wait.
    marked: Option<String>,
    sending: bool,
    /// Receipts that failed in a row; each one makes the wait before the next try longer.
    failures: u32,
    /// A receipt just failed: the next ask on the caller's clock turns this wait into a due
    /// time. The core has no clock of its own.
    wait: Option<Duration>,
    retry_due: Option<Millis>,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one room, each published on its own"
)]
#[derive(Debug, Default)]
struct State {
    /// Names one showing of a room, so a request that outlives a room switch (or opening the
    /// same room again) does not write into the new one.
    generation: u64,
    room: Option<String>,
    items: Vec<TimelineItem>,
    /// The items have had the open timeline's first `Reset`. Until then, batches from the
    /// timeline the room had before it was opened again are dropped.
    synced: bool,
    failure: Option<TimelineFailure>,
    typing: Vec<String>,
    loading_older: bool,
    older_failed: bool,
    /// How many items there were when the latest page of older history was asked for.
    items_before_page: usize,
    /// Pages of older history in a row that brought nothing to show.
    empty_pages: u8,
    at_start: bool,
    receipt: Receipt,
    /// Where the user had read up to, for the "New messages" line.
    anchor: Anchor,
    /// How many messages the room list counted unread when the room was shown.
    unread_at_open: u64,
    /// The user marked the room unread from a message: having it on screen does not read it.
    held_unread: bool,
    /// Kept across rooms: a send outlives the room it started in.
    outgoing: OutgoingStatus,
    /// What links to rooms read as.
    names: LinkNames,
    /// What is hidden for a word in it.
    covers: Covers,
    /// The rows last published, so an unchanged message keeps its strings.
    rows: present::RowCache,
    /// What the rows last published were made from has changed since.
    stale: bool,
    /// How the rows tell the time.
    time: TimePrefs,
    /// The changes the user chose not to see.
    hidden: HiddenNotices,
    /// The open room is a chat between two people, where a call rings and can be missed.
    direct: bool,
    /// The event the timeline shown is around; `None` for the live one.
    around: Option<String>,
    /// The timeline asked for in this one's place, which takes over with its first `Reset`.
    next: Option<jump::Next>,
    /// The user is told that going to a message, or back to the newest, is under way.
    past: Past,
    jump: Option<Jump>,
    /// The replies the user went from to what they answer, the last one last.
    replies: Vec<EventId>,
    /// Counts the jumps and the timelines asked for. Kept across rooms, so neither a jump's
    /// number nor a request's ticket is ever used twice.
    asked: u64,
}

/// What a [`TimelineVm`] says of the messages, made from the items.
struct Shown {
    rows: Arc<[TimelineRow]>,
    folds: Arc<[NoticeFold]>,
    new_messages_line: Option<EventId>,
    new_messages: usize,
}

/// What the timeline service shares with the futures it hands out.
#[derive(Debug)]
pub struct TimelineShared {
    vm: Observable<TimelineVm>,
    state: Mutex<State>,
    /// The user can see the app. Kept across rooms.
    focused: AtomicBool,
}

/// A ticket for a request that is running: the room it is about, and which showing of it.
#[derive(Debug, Clone)]
pub struct Showing {
    pub room: String,
    generation: u64,
}

impl Default for TimelineShared {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the view-model is published under the lock, so a stale snapshot never overwrites a newer one"
)]
impl TimelineShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(TimelineVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
            focused: AtomicBool::new(true),
        }
    }

    pub const fn vm(&self) -> &Observable<TimelineVm> {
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

    /// Leave `hidden` out from now on, among the rows shown already too.
    pub fn hide(&self, hidden: HiddenNotices) {
        let mut state = self.lock();
        if state.hidden != hidden {
            state.hidden = hidden;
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

    /// Tell of `state` as it is now, its rows built again.
    fn publish(&self, state: &mut State) {
        state.stale = true;
        self.publish_around(state);
    }

    /// Tell of a change to what is said around the rows, such as who types. They are built again
    /// only when the items changed too.
    fn publish_around(&self, state: &mut State) {
        let Shown {
            rows,
            folds,
            new_messages_line,
            new_messages,
        } = if std::mem::take(&mut state.stale) {
            Self::rows(state)
        } else {
            let shown = self.vm.snapshot();
            Shown {
                rows: Arc::clone(&shown.rows),
                folds: Arc::clone(&shown.folds),
                new_messages_line: shown.new_messages_line.clone(),
                new_messages: shown.new_messages,
            }
        };
        self.vm.publish(TimelineVm {
            room: state.room.as_deref().map(RoomId::new),
            rows,
            typing: state
                .typing
                .iter()
                .map(|name| name.as_str().into())
                .collect(),
            at_start: state.at_start,
            loading_older: state.loading_older,
            older_failed: state.older_failed,
            read_up_to: state.receipt.marked.as_deref().map(EventId::new),
            receipt_failed: state.receipt.failures > 0,
            new_messages_line,
            new_messages,
            failure: state.failure,
            outgoing: state.outgoing.clone(),
            folds,
            past: state.around.is_some().then_some(state.past),
            jump: state.jump.clone(),
            back: !state.replies.is_empty(),
            finding: state
                .next
                .as_ref()
                .is_some_and(|next| next.around.is_some()),
        });
    }

    fn rows(state: &mut State) -> Shown {
        let clock = state.time.clock();
        state.rows.set_clock(clock);
        state.rows.hide(state.hidden);
        let mut rows =
            present::told_rows(&state.items, &mut state.rows, &state.names, &state.covers);
        crate::call_story::tell(&mut rows, &state.items, state.direct, state.around.is_none());
        // An older part of the room says nothing about what is new, unless the user marked the
        // room unread from a message in it.
        let marked_here = matches!(&state.anchor, Anchor::From(event)
            if jump::has_event(&state.items, &EventId::new(event.as_str())));
        let (new_messages_line, new_messages) = if state.around.is_some() && !marked_here {
            (None, 0)
        } else {
            unread::line(&rows, &state.items, &state.anchor)
        };
        Shown {
            folds: present::folds(&rows).into(),
            rows: rows.into(),
            new_messages_line,
            new_messages,
        }
    }

    /// The raw items of the open room, for what has not moved behind the view-model yet.
    #[must_use]
    pub fn items(&self) -> Vec<TimelineItem> {
        self.lock().items.clone()
    }

    /// What `read` makes of the raw items of the open room, without a copy of them.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&[TimelineItem]) -> T) -> T {
        read(&self.lock().items)
    }

    /// The media of the open room's picture or file named `key`, with the sender's thumbnail
    /// and the encryption details a bare key lacks.
    #[must_use]
    pub fn media_for(&self, key: &str) -> Option<Media> {
        media_in(&self.lock().items, key)
    }

    /// The thread that the message `event` of the open room is a reply in.
    fn thread_of(&self, event: &EventId) -> Option<EventId> {
        self.lock().items.iter().find_map(|item| match &item.body {
            ItemBody::Event(reply)
                if matches!(&reply.event_ref, EventRef::Remote { event_id } if event_id == event.as_str()) =>
            {
                reply.thread_root.as_deref().map(EventId::new)
            }
            _ => None,
        })
    }

    /// Whether the open timeline has had its first `Reset`.
    #[must_use]
    pub fn synced(&self) -> bool {
        self.lock().synced
    }

    /// Show `room`, which the room list counted `unread_at_open` messages unread in, or none.
    pub fn show_room(&self, room: Option<&str>, unread_at_open: u64) {
        let mut state = self.lock();
        let generation = state.generation.saturating_add(1);
        *state = State {
            generation,
            room: room.map(str::to_owned),
            unread_at_open,
            outgoing: std::mem::take(&mut state.outgoing),
            asked: state.asked.saturating_add(1),
            names: std::mem::take(&mut state.names),
            time: std::mem::take(&mut state.time),
            covers: std::mem::take(&mut state.covers),
            hidden: state.hidden,
            ..State::default()
        };
        self.publish(&mut state);
    }

    /// Hand the open room, with its messages, to `other` in place of what it shows, and show
    /// none here. False, and nothing changed, while its messages have not come, or when an
    /// older part of it is shown or on its way.
    pub fn move_to(&self, other: &Self) -> bool {
        if !self.can_move() {
            return false;
        }
        let mut state = self.lock();
        let left = State {
            generation: state.generation.saturating_add(1),
            outgoing: state.outgoing.clone(),
            asked: state.asked.saturating_add(1),
            time: state.time.clone(),
            covers: state.covers.clone(),
            hidden: state.hidden,
            ..State::default()
        };
        let mut moved = std::mem::replace(&mut *state, left);
        self.publish(&mut state);
        drop(state);
        let mut kept = other.lock();
        moved.generation = kept.generation.saturating_add(1);
        moved.asked = kept.asked.saturating_add(1);
        moved.outgoing = std::mem::take(&mut kept.outgoing);
        // What was asked for here is answered here, where it is stale by now.
        moved.loading_older = false;
        moved.receipt.sending = false;
        moved.jump = None;
        *kept = moved;
        // The window it goes to says when it has the focus.
        other.focused.store(false, Ordering::Relaxed);
        other.publish(&mut kept);
        true
    }

    /// Whether [`Self::move_to`] has a room to hand over.
    pub fn can_move(&self) -> bool {
        let state = self.lock();
        state.synced && state.around.is_none() && state.next.is_none()
    }

    /// Name the links to the rooms of `list`. The rows are published again when a name changes.
    pub fn name_links(&self, list: &ObservableList<RoomRow>) {
        let mut state = self.lock();
        if state.names.update(list) {
            state.rows.clear();
            self.publish(&mut state);
        }
    }

    /// Whether the account may delete other people's messages in the open room. Rows are built
    /// again, and published if they differ, when this changes.
    pub fn set_redact_others(&self, redact_others: bool) {
        let mut state = self.lock();
        if state.rows.redact_others() != redact_others {
            state.rows.set_redact_others(redact_others);
            self.publish(&mut state);
        }
    }

    /// Whether the open room is a chat between two people. The rows are published again when
    /// this changes, since it says whether its calls were missed.
    pub fn set_direct(&self, direct: bool) {
        let mut state = self.lock();
        if state.direct != direct {
            state.direct = direct;
            self.publish(&mut state);
        }
    }

    /// Whether the open room's rows were built for an account that may delete other people's
    /// messages.
    pub fn redact_others(&self) -> bool {
        self.lock().rows.redact_others()
    }

    fn showing(state: &State) -> Option<Showing> {
        Some(Showing {
            room: state.room.clone()?,
            generation: state.generation,
        })
    }

    /// Record that a send has been asked for, so a GUI sees it pending at once.
    fn send_asked(&self) {
        let mut state = self.lock();
        state.outgoing.pending = state.outgoing.pending.saturating_add(1);
        self.publish_around(&mut state);
    }

    /// One send is no longer pending.
    fn send_left(&self) {
        let mut state = self.lock();
        state.outgoing.pending = state.outgoing.pending.saturating_sub(1);
        self.publish_around(&mut state);
    }

    /// Record how a send ended: either counted or the reason it failed.
    fn send_done(
        &self,
        room: &str,
        result: Result<(), ClientPortError>,
    ) -> Result<(), TimelineError> {
        let mut state = self.lock();
        state.outgoing.pending = state.outgoing.pending.saturating_sub(1);
        let outcome = match result {
            Ok(()) => {
                state.outgoing.sent = state.outgoing.sent.saturating_add(1);
                state.outgoing.error = None;
                Ok(())
            }
            Err(error) => {
                tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "message not sent");
                let error = TimelineError::Failed {
                    operation: "Sending the message",
                };
                state.outgoing.error = Some(error);
                Err(error)
            }
        };
        self.publish_around(&mut state);
        outcome
    }

    /// The room open now, if any.
    pub fn open(&self) -> Option<Showing> {
        let state = self.lock();
        Self::showing(&state)
    }

    /// Apply what the client has queued for the open room.
    pub fn pump(&self, port: &(impl MessagesPort + TypingPort)) {
        let mut state = self.lock();
        if Self::drain(&mut state, port) {
            self.publish_around(&mut state);
        }
    }

    /// As [`Self::pump`], for the room the client keeps whichever other one is open.
    pub fn pump_kept(&self, port: &impl MessagesPort) {
        let mut state = self.lock();
        if Self::drain_kept(&mut state, port) {
            self.publish_around(&mut state);
        }
    }

    fn drain_kept(state: &mut State, port: &impl MessagesPort) -> bool {
        let mut changed = false;
        while let Some(update) = port.poll_kept_room() {
            changed |= Self::apply_timeline(state, update);
        }
        while let Some(update) = port.poll_kept_typing() {
            changed |= Self::apply_typing(state, update);
        }
        changed
    }

    fn drain(state: &mut State, port: &(impl MessagesPort + TypingPort)) -> bool {
        let mut changed = false;
        while let Some(update) = port.poll_timeline() {
            changed |= Self::apply_timeline(state, update);
        }
        while let Some(update) = port.poll_typing() {
            changed |= Self::apply_typing(state, update);
        }
        changed
    }

    /// Apply one batch of the open room's timeline, as [`Self::pump`] does for each batch it
    /// takes from the client.
    pub fn apply_batch(&self, update: TimelineUpdate) {
        let mut state = self.lock();
        if Self::apply_timeline(&mut state, update) {
            self.publish_around(&mut state);
        }
    }

    fn apply_timeline(state: &mut State, update: TimelineUpdate) -> bool {
        // A batch for a room the user has already left is dropped.
        if state.room.as_deref() != Some(update.room_id.as_str()) {
            return false;
        }
        let TimelineUpdate {
            room_id,
            around,
            diffs,
            unread_from,
        } = update;
        let reset = matches!(diffs.first(), Some(ListDiff::Reset { .. }));
        if reset && jump::takes_over(state, around.as_ref()) {
            jump::take_over(state);
        }
        if around != state.around {
            return false;
        }
        if reset {
            state.synced = true;
            state.failure = None;
        }
        if !state.synced {
            return false;
        }
        state.stale = true;
        if let Err(error) = state.rows.apply(&mut state.items, diffs) {
            tracing::warn!(%error, room_id = %room_id, "timeline diff did not fit; the timeline may be stale");
            state.failure = Some(TimelineFailure::OutOfSync);
        }
        if state.around.is_none() {
            if let Some(event) = unread_from.filter(|_| state.anchor == Anchor::Pending) {
                state.anchor = Anchor::From(event);
            }
            state.anchor = unread::settle(&state.anchor, &state.items, state.unread_at_open);
        }
        true
    }

    /// Whether the user can see the app, as the frontend last said.
    #[must_use]
    pub fn focused(&self) -> bool {
        self.focused.load(Ordering::Relaxed)
    }

    /// The room the user is reading: the one shown, while the app has focus.
    #[must_use]
    pub fn reading(&self) -> Option<String> {
        if !self.focused() {
            return None;
        }
        let state = self.lock();
        // Someone looking at an older part of the room does not see what comes in.
        state.room.clone().filter(|_| state.around.is_none())
    }

    /// Whether `room`'s timeline is the one shown.
    pub fn shows(&self, room: &RoomId) -> bool {
        self.lock().room.as_deref() == Some(room.as_str())
    }

    /// The user can or cannot see the app now. Losing focus with no line showing moves the
    /// line after the newest message.
    pub fn focus_changed(&self, focused: bool) {
        let was = self.focused.swap(focused, Ordering::Relaxed);
        if focused || !was {
            return;
        }
        let mut state = self.lock();
        if !state.synced || state.around.is_some() {
            return;
        }
        let anchor = unread::on_blur(&state.anchor, &state.items);
        if anchor != state.anchor {
            state.anchor = anchor;
            self.publish(&mut state);
        }
    }

    fn apply_typing(state: &mut State, update: TypingUpdate) -> bool {
        if state.room.as_deref() != Some(update.room_id.as_str()) || state.typing == update.names {
            return false;
        }
        state.typing = update.names;
        true
    }

    /// Start loading older history, unless nothing should be asked.
    pub fn begin_older(&self) -> Option<Showing> {
        let mut state = self.lock();
        if state.loading_older || state.at_start || !state.synced {
            return None;
        }
        let showing = Self::showing(&state)?;
        state.loading_older = true;
        if std::mem::take(&mut state.older_failed) {
            state.empty_pages = 0;
        }
        state.items_before_page = state.items.len();
        self.publish_around(&mut state);
        Some(showing)
    }

    /// Finish a load of older history. The page the client queued is applied first, under
    /// the same lock, so no snapshot says the load is over (or the start reached) without it.
    pub fn older_done(
        &self,
        showing: &Showing,
        result: Result<bool, ClientPortError>,
        port: &(impl MessagesPort + TypingPort),
    ) {
        let mut state = self.lock();
        Self::drain(&mut state, port);
        self.older_ended(state, showing, result);
    }

    /// As [`Self::older_done`], for the kept room.
    pub fn kept_older_done(
        &self,
        showing: &Showing,
        result: Result<bool, ClientPortError>,
        port: &impl MessagesPort,
    ) {
        let mut state = self.lock();
        Self::drain_kept(&mut state, port);
        self.older_ended(state, showing, result);
    }

    fn older_ended(
        &self,
        mut state: MutexGuard<'_, State>,
        showing: &Showing,
        result: Result<bool, ClientPortError>,
    ) {
        if state.generation != showing.generation {
            self.publish_around(&mut state);
            return;
        }
        state.loading_older = false;
        match result {
            Ok(reached_start) => {
                tracing::debug!(room_id = %showing.room, reached_start, "older history loaded");
                state.at_start = reached_start;
                state.empty_pages = if state.items.len() > state.items_before_page {
                    0
                } else {
                    state.empty_pages.saturating_add(1)
                };
                if !reached_start && state.empty_pages >= MAX_EMPTY_PAGES {
                    state.older_failed = true;
                    tracing::warn!(room_id = %showing.room, pages = state.empty_pages, "older history brings nothing to show; waiting to be asked again");
                }
            }
            Err(error) => {
                state.older_failed = true;
                tracing::warn!(room_id = %showing.room, %error, cause = ?std::error::Error::source(&error), "older history not loaded");
            }
        }
        self.publish_around(&mut state);
    }

    /// Decide whether a receipt goes out now.
    pub fn begin_receipt(&self, now: Millis) -> Receipting {
        let mut state = self.lock();
        // Nothing new is on screen in an older part of the room, or on the way to one.
        if state.around.is_some() || state.next.is_some() || state.held_unread {
            return Receipting::Nothing;
        }
        let Some(showing) = Self::showing(&state) else {
            return Receipting::Nothing;
        };
        let Some(latest) = latest_remote_event(&state.items).map(str::to_owned) else {
            return Receipting::Nothing;
        };
        let receipt = &mut state.receipt;
        if receipt.sending || receipt.marked.as_deref() == Some(latest.as_str()) {
            return Receipting::Nothing;
        }
        if let Some(wait) = receipt.wait.take() {
            let wait_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
            receipt.retry_due = Some(Millis(now.0.saturating_add(wait_ms)));
        }
        if let Some(due) = receipt.retry_due
            && now < due
        {
            return Receipting::Wait(due);
        }
        receipt.sending = true;
        Receipting::Send { showing, latest }
    }

    pub fn receipt_done(
        &self,
        showing: &Showing,
        latest: String,
        result: Result<(), ClientPortError>,
    ) {
        let mut state = self.lock();
        if state.generation != showing.generation {
            return;
        }
        let receipt = &mut state.receipt;
        receipt.sending = false;
        match result {
            Ok(()) => {
                // Only now is the event marked: a failed receipt must go out again.
                receipt.marked = Some(latest);
                receipt.failures = 0;
                receipt.wait = None;
                receipt.retry_due = None;
            }
            Err(error) => {
                tracing::warn!(room_id = %showing.room, %error, cause = ?std::error::Error::source(&error), "room not marked read");
                receipt.wait = Some(retry_delay(receipt.failures));
                receipt.failures = receipt.failures.saturating_add(1);
            }
        }
        self.publish_around(&mut state);
    }
}

/// A send that has been asked for and not yet finished. Dropping it, as when the future that
/// holds it is dropped before it runs, takes the send out of the pending count.
pub struct PendingSend(Option<Arc<TimelineShared>>);

impl PendingSend {
    pub fn begin(shared: Arc<TimelineShared>) -> Self {
        shared.send_asked();
        Self(Some(shared))
    }

    /// Record how the send to `room` ended.
    ///
    /// # Errors
    /// [`TimelineError::Failed`] when the client refused it.
    pub fn finish(
        mut self,
        room: &str,
        result: Result<(), ClientPortError>,
    ) -> Result<(), TimelineError> {
        self.0
            .take()
            .map_or(Ok(()), |shared| shared.send_done(room, result))
    }
}

impl Drop for PendingSend {
    fn drop(&mut self) {
        if let Some(shared) = self.0.take() {
            shared.send_left();
        }
    }
}

/// What [`TimelineShared::begin_receipt`] decided.
#[derive(Debug)]
pub enum Receipting {
    Nothing,
    Wait(Millis),
    Send { showing: Showing, latest: String },
}

/// What the timeline service needs of the client.
///
/// The queues it drains and the requests it makes. Wider than the feature ports because paging
/// back lives with the rooms port, which a shared handle does not forward.
pub trait TimelinePort: MessagesPort + ThreadsPort + TypingPort + ReceiptsPort {
    /// Load older history into the open room `room_id`; resolves `true` at the room's start.
    fn paginate_older(
        &self,
        room_id: String,
    ) -> photon_platform::BoxFuture<'static, Result<bool, ClientPortError>>;
}

impl<T: crate::client_port::ClientPort + ?Sized> TimelinePort for Arc<T> {
    fn paginate_older(
        &self,
        room_id: String,
    ) -> photon_platform::BoxFuture<'static, Result<bool, ClientPortError>> {
        crate::client_port::RoomsPort::paginate_back(&**self, room_id)
    }
}

#[cfg(feature = "fake")]
impl TimelinePort for crate::FakePort {
    fn paginate_older(
        &self,
        room_id: String,
    ) -> photon_platform::BoxFuture<'static, Result<bool, ClientPortError>> {
        crate::client_port::RoomsPort::paginate_back(self, room_id)
    }
}

impl TimelinePort for crate::client_port::RealPort {
    fn paginate_older(
        &self,
        room_id: String,
    ) -> photon_platform::BoxFuture<'static, Result<bool, ClientPortError>> {
        crate::client_port::RoomsPort::paginate_back(self, room_id)
    }
}

impl<P: TimelinePort + Clone + Send + 'static> Core<P> {
    /// Give the open room's rows what the room list knows for it: the account's power, whether
    /// it is a direct chat, and the names of the rooms its messages link to.
    fn sync_powers(&self) {
        let open = self.timeline.open();
        let redact_others = open
            .as_ref()
            .is_some_and(|showing| self.rooms.redact_others_in(&showing.room));
        self.timeline
            .set_direct(open.is_some_and(|showing| self.rooms.is_direct(&showing.room)));
        self.timeline.set_redact_others(redact_others);
        self.thread.set_redact_others(redact_others);
        self.timeline.name_links(self.rooms.list());
        self.thread.name_links(self.rooms.list());
        if let Some(room) = self.kept_thread.room() {
            self.kept_thread
                .set_redact_others(self.rooms.redact_others_in(&room));
            self.kept_thread.name_links(self.rooms.list());
        }
        if let Some(Showing { room, .. }) = self.kept_room.open() {
            self.kept_room
                .set_redact_others(self.rooms.redact_others_in(&room));
            self.kept_room.set_direct(self.rooms.is_direct(&room));
            self.kept_room.name_links(self.rooms.list());
        }
    }
}

impl<P> Core<P> {
    /// Whether other people may see how far this account has read.
    pub(crate) fn read_receipts_shown(&self) -> bool {
        self.settings
            .value::<PrivacyPrefs>()
            .unwrap_or_default()
            .read_receipts
    }

    /// Whether photos and videos go without the place they were made.
    pub(crate) fn strips_photo_details(&self) -> bool {
        self.settings
            .value::<PrivacyPrefs>()
            .unwrap_or_default()
            .strip_photo_details
    }
}

/// Sending a file to the open room or to the thread kept in its own window.
impl<P: MessagesPort + Clone + Send + 'static> Core<P> {
    /// Send `file` to `room`, and to the thread it names.
    pub(crate) fn send_file_to(
        &self,
        room: String,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>> {
        tracing::debug!(bytes = file.bytes.len(), "sending a file");
        let port = self.port.clone();
        let strip = self.strips_photo_details();
        let player = self.media.videos.hand.player();
        let lasts = self.session_lasts();
        Box::pin(
            async move {
                let bytes = if strip {
                    without_details(file.bytes).map_err(|error| {
                        tracing::warn!(room_id = %room, %error, "file not sent");
                        SendFileFailed::DetailsNotRemoved
                    })?
                } else {
                    file.bytes
                };
                let details = sent_details::details(&bytes);
                let bytes = Arc::new(bytes);
                let details = with_poster(player, &bytes, details).await;
                // Reading a video takes a while, and another account may be in use by now.
                if !lasts() {
                    tracing::warn!(room_id = %room, "file not sent: its account is no longer in use");
                    return Err(SendFileFailed::Failed);
                }
                let sent = port.send_file(
                    room.clone(),
                    file.thread_root.map(|id| id.to_string()),
                    OutgoingFile {
                        details,
                        filename: file.filename,
                        bytes: Arc::unwrap_or_clone(bytes),
                        caption: file.caption.filter(|caption| !caption.trim().is_empty()),
                        in_reply_to: file.in_reply_to.map(|id| id.to_string()),
                        voice: None,
                    },
                );
                sent.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "file not sent");
                    SendFileFailed::Failed
                })
            }
            .instrument(tracing::info_span!("timeline.send_file")),
        )
    }
}

/// `message` for `room`, as the client takes it.
#[must_use]
pub fn outgoing_text(room: String, message: OutgoingMessage) -> OutgoingText {
    OutgoingText {
        room_id: room,
        body: message.body,
        thread_root: message.thread_root.map(|id| id.to_string()),
        in_reply_to: message.in_reply_to.map(|id| id.to_string()),
        mentions: message
            .mentions
            .into_iter()
            .map(|span| Mention {
                target: match span.target {
                    MentionTarget::User(user) => ClientMentionTarget::User(user.to_string()),
                    MentionTarget::Room => ClientMentionTarget::Room,
                    MentionTarget::Group(members) => ClientMentionTarget::Group(
                        members.iter().map(ToString::to_string).collect(),
                    ),
                    MentionTarget::Emoji(emoji) => {
                        ClientMentionTarget::Emoji(photon_client::CustomEmoji {
                            address: emoji.picture.as_str().to_owned(),
                            name: emoji.name.to_string(),
                            says: emoji.says.to_string(),
                        })
                    }
                    // The client finds a better way in when it knows the room.
                    MentionTarget::OtherRoom(room) => {
                        let via = server_of(room.as_str()).map(ToOwned::to_owned);
                        ClientMentionTarget::RoomLink(room_link(room.as_str(), via.as_slice()))
                    }
                },
                start: span.start,
                end: span.end,
            })
            .collect(),
        style: match message.style {
            MessageStyle::Action => photon_client::MessageStyle::Action,
            MessageStyle::Markdown => photon_client::MessageStyle::Markdown,
            MessageStyle::Plain => photon_client::MessageStyle::Plain,
            MessageStyle::Silent => photon_client::MessageStyle::Silent,
        },
    }
}

impl<P: TimelinePort + Clone + Send + 'static> TimelineApi for Core<P> {
    fn timeline(&self) -> &Observable<TimelineVm> {
        self.timeline.vm()
    }

    #[tracing::instrument(name = "timeline.show_room", skip(self))]
    fn show_room(&self, room: Option<&str>) {
        let unread = room.map_or(0, |room| self.rooms.unread_in(room));
        // A thread belongs to the room it was opened in.
        self.close_thread();
        if self.timeline.vm().snapshot().room.as_ref().map(RoomId::as_str) != room {
            // The call goes on over any room, and so does what it watches.
            if self.calls.together().keeps() {
                self.media.voice.stop();
            } else {
                self.media.stop_playing();
            }
            self.media.recorder.stop();
        }
        self.timeline.show_room(room, unread);
        self.sync_powers();
    }

    #[tracing::instrument(name = "timeline.pump", skip_all)]
    fn pump(&self) {
        self.sync_powers();
        self.timeline.pump(&self.port);
        let timeline = self.timeline.vm();
        let version = timeline.version();
        if self.forum.wants(timeline.snapshot().room.as_ref(), version) {
            self.timeline.read(|items| self.forum.messages(version, items));
        }
        self.thread.pump(&self.port);
        self.kept_thread.pump_kept(&self.port);
        self.kept_room.pump_kept(&self.port);
        let lists = [&self.timeline, &self.kept_room].map(|room| room.vm().version());
        let threads = [&self.thread, &self.kept_thread].map(|thread| thread.vm().version());
        let row_of = |event: &_| self.row_of(event).map(|(_, row)| row);
        self.translations.follow([lists, threads], row_of);
    }

    fn parse_event_id(&self, text: &str) -> Option<EventId> {
        parse_event_id(text)
    }

    fn parse_user_id(&self, text: &str) -> Option<UserId> {
        parse_user_id(text)
    }

    fn send(
        &self,
        _session: &Session<SignedIn>,
        message: OutgoingMessage,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let Some(showing) = self.timeline.open() else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let sent = self.port.send_message(outgoing_text(showing.room.clone(), message));
        let pending = PendingSend::begin(Arc::clone(&self.timeline));
        Box::pin(
            async move { pending.finish(&showing.room, sent.await) }
                .instrument(tracing::info_span!("timeline.send")),
        )
    }

    fn load_older(&self) -> Option<BoxFuture<()>> {
        let showing = self.timeline.begin_older()?;
        let shared = Arc::clone(&self.timeline);
        let port = self.port.clone();
        let loading = self.port.paginate_older(showing.room.clone());
        Some(Box::pin(
            async move { shared.older_done(&showing, loading.await, &port) }
                .instrument(tracing::info_span!("timeline.load_older")),
        ))
    }

    fn send_file(
        &self,
        _session: &Session<SignedIn>,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>> {
        let Some(showing) = self.timeline.open() else {
            return Box::pin(std::future::ready(Err(SendFileFailed::NoRoomOpen)));
        };
        self.send_file_to(showing.room, file)
    }

    fn retry_send(
        &self,
        _session: &Session<SignedIn>,
        message: &UnsentId,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let Some(room) = self.room_with(message.as_str()) else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let retried = self
            .port
            .retry_send(room.clone(), message.to_string());
        Box::pin(
            async move {
                retried.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "unsent message not tried again");
                    TimelineError::Failed {
                        operation: "Sending the message again",
                    }
                })
            }
            .instrument(tracing::info_span!("timeline.retry_send")),
        )
    }

    fn delete_unsent(
        &self,
        _session: &Session<SignedIn>,
        message: &UnsentId,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let Some(room) = self.room_with(message.as_str()) else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let deleted = self
            .port
            .delete_unsent(room.clone(), message.to_string());
        Box::pin(
            async move {
                deleted.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "unsent message not deleted");
                    TimelineError::Failed {
                        operation: "Deleting the message",
                    }
                })
            }
            .instrument(tracing::info_span!("timeline.delete_unsent")),
        )
    }

    fn redact(
        &self,
        _session: &Session<SignedIn>,
        event: &EventId,
        _cap: &CanRedact,
        reason: &str,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let Some(room) = self.room_with(event.as_str()) else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let reason = reason.trim();
        let deleted = self.port.delete_message(
            room.clone(),
            event.to_string(),
            (!reason.is_empty()).then(|| reason.to_owned()),
        );
        Box::pin(
            async move {
                deleted.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "message not deleted");
                    if matches!(error, ClientPortError::EditsLeft) {
                        TimelineError::EditsLeft
                    } else {
                        TimelineError::Failed {
                            operation: "Deleting the message",
                        }
                    }
                })
            }
            .instrument(tracing::info_span!("timeline.redact")),
        )
    }

    fn edit(
        &self,
        _session: &Session<SignedIn>,
        event: &EventId,
        body: String,
        _cap: &CanEdit,
    ) -> BoxFuture<Result<(), EditFailed>> {
        let Some(room) = self.room_with(event.as_str()) else {
            return Box::pin(std::future::ready(Err(EditFailed::NoRoomOpen)));
        };
        let edited = self
            .port
            .edit_message(room.clone(), event.to_string(), body);
        Box::pin(
            async move {
                edited.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "message not edited");
                    EditFailed::Failed
                })
            }
            .instrument(tracing::info_span!("timeline.edit")),
        )
    }

    fn thread(&self) -> &Observable<ThreadVm> {
        self.thread.vm()
    }

    fn open_thread(
        &self,
        _session: &Session<SignedIn>,
        root: &EventId,
    ) -> BoxFuture<Result<(), ThreadFailed>> {
        let Some(showing) = self.timeline.open() else {
            return Box::pin(std::future::ready(Err(ThreadFailed::NoRoomOpen)));
        };
        // No thread starts from a reply in one, so that opens its own.
        let root = &self.timeline.thread_of(root).unwrap_or_else(|| root.clone());
        let opening = self.thread.begin(ThreadRef {
            room: showing.room.clone(),
            root: root.to_string(),
        });
        let shared = Arc::clone(&self.thread);
        let list = Arc::clone(&self.thread_list);
        let forum = Arc::clone(&self.forum);
        let port = self.port.clone();
        let root = root.clone();
        let opened = port.open_thread(showing.room.clone(), root.to_string());
        let private = !self.read_receipts_shown();
        Box::pin(
            async move {
                shared.opened(&opening, opened.await)?;
                list.opened(&root);
                forum.opened(&root);
                let marked = port.mark_thread_read(showing.room, root.to_string(), private).await;
                if let Err(error) = marked {
                    tracing::debug!(%error, "the thread was not marked read");
                }
                Ok(())
            }
                .instrument(tracing::info_span!("timeline.open_thread")),
        )
    }

    #[tracing::instrument(name = "timeline.close_thread", skip(self))]
    fn close_thread(&self) {
        self.port.close_thread();
        self.thread.close();
    }

    fn react(
        &self,
        _session: &Session<SignedIn>,
        event: &EventId,
        key: &str,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let Some(room) = self.room_with(event.as_str()) else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let toggled =
            self.port
                .toggle_reaction(room.clone(), event.to_string(), key.to_owned());
        Box::pin(
            async move {
                toggled.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "reaction not changed");
                    TimelineError::Failed {
                        operation: "Reacting to the message",
                    }
                })
            }
            .instrument(tracing::info_span!("timeline.react")),
        )
    }

    #[tracing::instrument(name = "timeline.mark_read", skip(self))]
    fn mark_read(&self, now: Millis) -> MarkRead {
        match self.timeline.begin_receipt(now) {
            Receipting::Nothing => MarkRead::Nothing,
            Receipting::Wait(due) => MarkRead::Wait(due),
            Receipting::Send { showing, latest } => {
                let shared = Arc::clone(&self.timeline);
                let sending = self.port.mark_read(showing.room.clone(), !self.read_receipts_shown());
                MarkRead::Send(Box::pin(
                    async move { shared.receipt_done(&showing, latest, sending.await) }
                        .instrument(tracing::info_span!("timeline.send_receipt")),
                ))
            }
        }
    }

    fn notice_typing(&self, id: &DraftId, now: Millis) -> Option<BoxFuture<()>> {
        let room = crate::mentions::room_of(id)?;
        let showing = [&self.timeline, &self.kept_room]
            .into_iter()
            .filter_map(|shown| shown.open())
            .find(|showing| showing.room == room.as_str())?;
        let typing = self.typing.due(id, &self.drafts.get(id).text, now)?;
        let sent = self.port.set_typing(showing.room.clone(), typing);
        Some(Box::pin(
            async move {
                if let Err(error) = sent.await {
                    tracing::debug!(room_id = %showing.room, typing, %error, "typing notice not sent");
                }
            }
            .instrument(tracing::info_span!("timeline.notice_typing")),
        ))
    }

    #[tracing::instrument(name = "timeline.focus_changed", skip(self))]
    fn focus_changed(&self, focused: bool) {
        self.timeline.focus_changed(focused);
        self.calls_page.window_focused(focused);
    }
}
