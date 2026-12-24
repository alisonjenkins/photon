//! Raised hands and emoji in the running call, served through `CallReactionsApi` (spec 021 C5).
//!
//! The port reports what every room's call gets; only the call this device is in shows here.
//! Joining looks up the hands that were up already, once. Each emoji shows for
//! [`SHOWN_FOR`], and a person's next one waits for it to go, as in Element Call, so nobody
//! can flood the call.

use std::collections::BTreeSet;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::call_reactions::{CallReactionsVm, ReactionFailure, ShownReaction};
use photon_api::{Observable, RoomId, UserId};
use photon_client::{CallReaction, RaisedHand};
use photon_platform::MaybeSend;

use crate::request_ui_wake;
use crate::runtime::{KeyClock, shared_clock};

/// How long an emoji shows, as in Element Call.
pub const SHOWN_FOR: Duration = Duration::from_secs(3);

/// An emoji that shows.
#[derive(Debug)]
struct Shown {
    user: String,
    emoji: Arc<str>,
    /// When it goes, on the service's clock.
    ends_ms: u64,
}

#[derive(Debug, Default)]
struct State {
    /// The room of the call this is for.
    room: Option<RoomId>,
    me: String,
    /// The first to go up first.
    hands: Vec<RaisedHand>,
    /// The redactions heard in this call, for a lookup that was asked before one of them.
    redacted: HashSet<String>,
    shown: Vec<Shown>,
    /// Whose emoji the user chose not to see.
    hidden: BTreeSet<String>,
    failure: Option<ReactionFailure>,
    /// The hand is being raised or lowered.
    moving: bool,
    /// The hands that were up before this device joined are still to be looked up.
    look_up: bool,
    /// A future from [`CallReactionsShared::start`] is taking emoji away.
    running: bool,
}

/// The hands and emoji of the running call.
pub struct CallReactionsShared {
    vm: Observable<CallReactionsVm>,
    state: Mutex<State>,
    clock: Mutex<Arc<dyn KeyClock + Send + Sync>>,
}

impl std::fmt::Debug for CallReactionsShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallReactionsShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl Default for CallReactionsShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(CallReactionsVm::default(), request_ui_wake),
            state: Mutex::default(),
            clock: Mutex::new(shared_clock()),
        }
    }
}

/// What a press on the hand asks of the homeserver.
#[derive(Debug, PartialEq, Eq)]
pub enum HandMove {
    Raise,
    /// Take back these reactions, by event id.
    Lower(Vec<String>),
}

impl CallReactionsShared {
    /// Time the emoji by `clock` from now on.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    pub const fn vm(&self) -> &Observable<CallReactionsVm> {
        &self.vm
    }

    fn clock(&self) -> Arc<dyn KeyClock + Send + Sync> {
        Arc::clone(&self.clock.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the state, and publish what shows if that changed.
    fn edit<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let answer = change(&mut state);
        let vm = vm_of(&state);
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
        drop(state);
        answer
    }

    /// `me` is in the call of `room` now, or in none. Asked at each new call, `hidden` says
    /// whose emoji not to show.
    pub fn follow(
        &self,
        room: Option<&RoomId>,
        me: &UserId,
        hidden: impl FnOnce() -> BTreeSet<String>,
    ) {
        if self.state().room.as_ref() == room {
            return;
        }
        self.edit(|state| {
            *state = State {
                room: room.cloned(),
                me: me.as_str().to_owned(),
                look_up: room.is_some(),
                hidden: hidden(),
                // The one that runs sees that nothing shows any more, and ends.
                running: state.running,
                ..State::default()
            };
        });
    }

    /// Show no emoji of the people in `hidden` from now on.
    pub fn hide(&self, hidden: BTreeSet<String>) {
        self.edit(|state| {
            state.shown.retain(|shown| !hidden.contains(&shown.user));
            state.hidden = hidden;
        });
    }

    /// Take in one thing that happened in some room's call.
    pub fn heard(&self, reaction: CallReaction) {
        let now = self.clock().now_ms();
        self.edit(|state| {
            if state.room.as_ref().map(RoomId::as_str) != Some(reaction.room_id()) {
                return;
            }
            match reaction {
                CallReaction::Hand { hand, .. } => state.raise(hand),
                CallReaction::Redacted { event_id, .. } => {
                    state.hands.retain(|hand| hand.event_id != event_id);
                    state.redacted.insert(event_id);
                }
                CallReaction::Emoji { user_id, .. } if state.hidden.contains(&user_id) => {}
                CallReaction::Emoji { user_id, emoji, .. } => {
                    state.show(user_id, emoji.into(), now);
                }
                CallReaction::Memberships { memberships, .. } => state
                    .hands
                    .retain(|hand| memberships.contains(&hand.membership)),
            }
        });
    }

    /// The room whose raised hands are to be looked up now, once for each call.
    pub fn hands_to_look_up(&self) -> Option<RoomId> {
        let mut state = self.state();
        std::mem::take(&mut state.look_up)
            .then(|| state.room.clone())
            .flatten()
    }

    /// The hands that were up in `room`'s call when it was joined.
    pub fn found(&self, room: &RoomId, hands: Vec<RaisedHand>) {
        self.edit(|state| {
            if state.room.as_ref() == Some(room) {
                for hand in hands {
                    state.raise(hand);
                }
            }
        });
    }

    /// The user wants their hand up in `room`'s call, or down: what to ask of the homeserver, if
    /// it is not so already and nothing is being asked.
    pub fn move_hand(&self, room: &RoomId, raised: bool) -> Option<HandMove> {
        self.edit(|state| {
            if state.moving || state.room.as_ref() != Some(room) {
                return None;
            }
            let mine = state.my_hands();
            let ask = match (raised, mine.is_empty()) {
                (true, true) => HandMove::Raise,
                (false, false) => HandMove::Lower(mine),
                (true, false) | (false, true) => return None,
            };
            state.moving = true;
            state.failure = None;
            Some(ask)
        })
    }

    /// The hand went up as `hand` in `room`, or did not.
    pub fn raised(&self, room: &RoomId, hand: Option<RaisedHand>) {
        self.moved(room, |state| match hand {
            Some(hand) => state.raise(hand),
            None => state.failure = Some(ReactionFailure::HandNotRaised),
        });
    }

    /// The reactions in `lowered` were taken back in `room`; `all` says whether that is each one
    /// asked for.
    pub fn lowered(&self, room: &RoomId, lowered: &[String], all: bool) {
        self.moved(room, |state| {
            state.hands.retain(|hand| !lowered.contains(&hand.event_id));
            state.redacted.extend(lowered.iter().cloned());
            if !all {
                state.failure = Some(ReactionFailure::HandNotLowered);
            }
        });
    }

    /// The answer about a hand in `room` came, which may be the call before this one.
    fn moved(&self, room: &RoomId, change: impl FnOnce(&mut State)) {
        self.edit(|state| {
            if state.room.as_ref() == Some(room) {
                state.moving = false;
                change(state);
            }
        });
    }

    /// Show the user's own `emoji` at once. False when their last one still shows, and this one
    /// is not to be sent.
    pub fn react(&self, room: &RoomId, emoji: &str) -> bool {
        let now = self.clock().now_ms();
        self.edit(|state| {
            if state.room.as_ref() != Some(room) {
                return false;
            }
            state.failure = None;
            let me = state.me.clone();
            state.show(me, emoji.into(), now)
        })
    }

    /// The user's own emoji did not go out: it goes from their tile too.
    pub fn not_sent(&self, room: &RoomId) {
        self.edit(|state| {
            if state.room.as_ref() == Some(room) {
                let me = &state.me;
                state.shown.retain(|shown| &shown.user != me);
                state.failure = Some(ReactionFailure::EmojiNotSent);
            }
        });
    }

    /// The future that takes the emoji away again, when one shows and none runs yet.
    pub fn start(self: &Arc<Self>) -> Option<impl Future<Output = ()> + MaybeSend + 'static> {
        let mut state = self.state();
        if state.running || state.shown.is_empty() {
            return None;
        }
        state.running = true;
        drop(state);
        let shared = Arc::clone(self);
        Some(async move {
            while let Some(wait) = shared.tick() {
                shared.clock().sleep(wait).await;
            }
        })
    }

    /// Take the emoji whose time is over away. Returns how long until the next one goes, in ms;
    /// `None` once none shows, and the future that asked is over.
    fn tick(&self) -> Option<u64> {
        let now = self.clock().now_ms();
        self.edit(|state| {
            state.shown.retain(|shown| shown.ends_ms > now);
            let next = state
                .shown
                .iter()
                .map(|shown| shown.ends_ms.saturating_sub(now))
                .min();
            state.running = next.is_some();
            next
        })
    }
}

impl State {
    /// `hand` goes up, at its place in line. A person with several devices in the call has one
    /// place, their first.
    fn raise(&mut self, hand: RaisedHand) {
        let known = self.hands.iter().any(|up| up.event_id == hand.event_id);
        if known || self.redacted.contains(&hand.event_id) {
            return;
        }
        let at = self
            .hands
            .partition_point(|up| up.raised_ms <= hand.raised_ms);
        self.hands.insert(at, hand);
    }

    fn my_hands(&self) -> Vec<String> {
        self.hands
            .iter()
            .filter(|hand| hand.user_id == self.me)
            .map(|hand| hand.event_id.clone())
            .collect()
    }

    /// Show `emoji` for `user`, unless one of theirs still shows.
    fn show(&mut self, user: String, emoji: Arc<str>, now: u64) -> bool {
        self.shown.retain(|shown| shown.ends_ms > now);
        if self.shown.iter().any(|shown| shown.user == user) {
            return false;
        }
        let shown_for = u64::try_from(SHOWN_FOR.as_millis()).unwrap_or(u64::MAX);
        self.shown.push(Shown {
            user,
            emoji,
            ends_ms: now.saturating_add(shown_for),
        });
        true
    }
}

fn vm_of(state: &State) -> CallReactionsVm {
    let mut hands: Vec<UserId> = Vec::new();
    for hand in &state.hands {
        if !hands.iter().any(|up| up.as_str() == hand.user_id) {
            hands.push(UserId::new(hand.user_id.as_str()));
        }
    }
    CallReactionsVm {
        own_hand: hands.iter().any(|up| up.as_str() == state.me),
        hands: hands.into(),
        shown: state
            .shown
            .iter()
            .map(|shown| ShownReaction {
                user: UserId::new(shown.user.as_str()),
                emoji: Arc::clone(&shown.emoji),
            })
            .collect(),
        hidden: state.hidden.iter().map(|user| UserId::new(user.as_str())).collect(),
        failure: state.failure,
    }
}
