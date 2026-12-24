//! Being called, served through `RingingApi` (spec 021 T010).
//!
//! The port reports a caller's notification; it rings here until one of these stops it:
//!
//! - this account declines it, here or on another device;
//! - this account is in the room's call, joined here or on another device;
//! - the caller, once seen in the room's call, is gone from it;
//! - its time runs out.
//!
//! A chat between two people rings, and so does a call someone asks this account into by name.
//! For the rest of a larger room, and when the caller only asks to
//! notify, the user gets a notification and nothing rings.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::ringing::{CallKind, CutOffCallVm, IncomingCallVm, RingingVm};
use photon_api::sounds::SoundId;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_api::{Observable, RoomId, UserId};
use photon_client::{CallAlert, CallIntent, CallNotification};
use photon_platform::MaybeSend;

use crate::call_log::{CallEnd, CallLog};
use crate::events::Events;
use crate::request_ui_wake;
use crate::rooms::{RoomsShared, person_of};
use crate::runtime::{KeyClock, shared_clock};

/// How often the ringtone plays while a call rings.
pub const RING_EVERY: Duration = Duration::from_secs(3);

/// One call that rings.
#[derive(Debug)]
struct Ringing {
    vm: IncomingCallVm,
    notification_id: String,
    /// When its time runs out, on the service's clock.
    ends_ms: u64,
    /// The room's call was seen with the caller in it.
    caller_seen: bool,
}

#[derive(Default)]
struct State {
    calls: Vec<Ringing>,
    /// The call to offer again after a restart.
    cut_off: Option<CutOffCallVm>,
    /// A future from [`RingingShared::start`] is running.
    running: bool,
}

/// Whether `call` rings here, and is not only told of.
const fn rings(call: &CallNotification) -> bool {
    call.ring && (call.direct || call.by_name)
}

const fn kind_of(intent: CallIntent) -> CallKind {
    match intent {
        CallIntent::Audio => CallKind::Voice,
        CallIntent::Video | CallIntent::Unspecified => CallKind::Video,
    }
}

/// The calls that ring, and the clock that ends them.
pub struct RingingShared {
    vm: Observable<RingingVm>,
    state: Mutex<State>,
    events: Arc<Events>,
    /// Told of the calls that were missed.
    rooms: Arc<RoomsShared>,
    /// Told how each call ended.
    log: Arc<CallLog>,
    clock: Mutex<Arc<dyn KeyClock + Send + Sync>>,
}

impl std::fmt::Debug for RingingShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RingingShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

/// Where the user's attention is as an alert comes in.
#[derive(Debug, Clone, Copy)]
pub struct Attention<'a> {
    /// Photon's window has keyboard focus.
    pub focused: bool,
    /// The room on screen in a focused window.
    pub reading: Option<&'a str>,
}

impl RingingShared {
    #[must_use]
    pub fn new(events: Arc<Events>, rooms: Arc<RoomsShared>, log: Arc<CallLog>) -> Self {
        Self {
            vm: Observable::new(RingingVm::default(), request_ui_wake),
            state: Mutex::default(),
            events,
            rooms,
            log,
            clock: Mutex::new(shared_clock()),
        }
    }

    /// Time the calls by `clock` from now on.
    pub fn use_clock(&self, clock: Arc<dyn KeyClock + Send + Sync>) {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    pub const fn vm(&self) -> &Observable<RingingVm> {
        &self.vm
    }

    /// The clock the calls are timed by.
    pub fn clock(&self) -> Arc<dyn KeyClock + Send + Sync> {
        Arc::clone(&self.clock.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the ringing calls, and publish them if that changed which ring.
    fn edit(&self, change: impl FnOnce(&mut Vec<Ringing>)) {
        let mut state = self.state();
        change(&mut state.calls);
        self.publish(&state);
        drop(state);
    }

    /// Offer `call` again after a restart, or nothing.
    pub fn offer_cut_off(&self, call: Option<CutOffCallVm>) {
        let mut state = self.state();
        state.cut_off = call;
        self.publish(&state);
        drop(state);
    }

    /// Publish `state` if it shows something else than before. The caller holds its lock, so
    /// publishes keep their order.
    fn publish(&self, state: &State) {
        let rings_in = |room: &RoomId| state.calls.iter().any(|call| call.vm.room == *room);
        let next = RingingVm {
            calls: state.calls.iter().map(|call| call.vm.clone()).collect(),
            // The same call ringing is offer enough.
            cut_off: state.cut_off.clone().filter(|call| !rings_in(&call.room)),
        };
        if *self.vm.snapshot() != next {
            self.vm.publish(next);
        }
    }

    /// The time on the clock the calls are timed by.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        self.clock().now_ms()
    }

    /// Stop the calls `ended` picks because this account took or turned them down, which the
    /// list of past calls says as `end`.
    fn settle(
        &self,
        why: &'static str,
        end: CallEnd,
        mut ended: impl FnMut(&mut Ringing) -> bool,
    ) {
        let mut over = Vec::new();
        self.stop(why, |call| {
            let ends = ended(call);
            if ends {
                over.push((call.vm.room.clone(), call.vm.kind));
            }
            ends
        });
        for (room, kind) in over {
            self.log.rang(&room, kind, end);
        }
    }

    /// Stop the calls `ended` picks, logging `why`.
    fn stop(&self, why: &'static str, mut ended: impl FnMut(&mut Ringing) -> bool) {
        self.edit(|calls| {
            calls.retain_mut(|call| {
                let stops = ended(call);
                if stops {
                    tracing::info!(room = %call.vm.room, why, "the call stopped ringing");
                }
                !stops
            });
        });
    }

    /// Stop the calls `ended` picks because nobody here took them, and have the room list say
    /// so.
    fn miss(&self, why: &'static str, mut ended: impl FnMut(&mut Ringing) -> bool) {
        let mut missed = Vec::new();
        self.stop(why, |call| {
            let ends = ended(call);
            if ends {
                missed.push((call.vm.room.clone(), call.vm.kind));
            }
            ends
        });
        for (room, kind) in missed {
            self.rooms.call_missed(&room);
            self.log.rang(&room, kind, CallEnd::Missed);
        }
    }

    /// Take in one alert. `me` is the signed-in account, and `in_call` says whether it is in a
    /// room's call already.
    pub fn heard(
        &self,
        alert: CallAlert,
        me: &UserId,
        in_call: impl Fn(&str) -> bool,
        attention: Attention<'_>,
    ) {
        match alert {
            CallAlert::Declined {
                room_id,
                notification_id,
                user_id,
            } => {
                if user_id == me.as_str() {
                    self.log.declined_elsewhere(&room_id);
                    self.settle("declined on another device", CallEnd::Declined, |call| {
                        call.notification_id == notification_id
                    });
                }
            }
            CallAlert::Started(call) if in_call(&call.room_id) => {
                tracing::debug!(room = %call.room_id, "already in the call; not ringing");
            }
            CallAlert::Started(call) => self.started(call, attention),
            CallAlert::Past { call, sent_ms } => {
                if rings(&call) {
                    let room = RoomId::new(call.room_id.as_str());
                    self.log.rang_unheard(&room, kind_of(call.intent), sent_ms);
                }
            }
        }
    }

    fn started(&self, call: CallNotification, attention: Attention<'_>) {
        let rings = rings(&call);
        let caller = person_of(&call.caller);
        let kind = kind_of(call.intent);
        // A ringing call has its card in the window; a quiet one has only this, unless the
        // room, which shows the call, is on screen.
        let told = if rings {
            attention.focused
        } else {
            attention.reading == Some(call.room_id.as_str())
        };
        if !told {
            self.events.notify(NotificationVm {
                room: RoomId::new(call.room_id.as_str()),
                title: call.room_name.clone(),
                body: if rings {
                    kind.incoming().to_owned()
                } else {
                    format!("{} started a call", caller.name)
                },
                kind: NotificationKind::Call,
            });
        }
        if !rings {
            return;
        }
        let ringing = Ringing {
            vm: IncomingCallVm {
                room: RoomId::new(call.room_id.as_str()),
                caller: caller.user,
                caller_name: caller.name,
                caller_avatar: caller.avatar,
                kind,
            },
            notification_id: call.notification_id,
            ends_ms: self
                .clock()
                .now_ms()
                .saturating_add(u64::try_from(call.rings_for.as_millis()).unwrap_or(u64::MAX)),
            caller_seen: false,
        };
        self.edit(|calls| {
            calls.retain(|other| other.vm.room != ringing.vm.room);
            calls.insert(0, ringing);
        });
    }

    /// Follow who is in each room's call: `people` gives the user ids of a room's.
    pub fn follow(&self, me: &UserId, people: impl Fn(&str) -> Vec<String>) {
        if self.state().calls.is_empty() {
            return;
        }
        self.settle("answered on another device", CallEnd::Elsewhere, |call| {
            let people = people(call.vm.room.as_str());
            people.iter().any(|user| user == me.as_str())
        });
        self.miss("the caller gave up", |call| {
            let people = people(call.vm.room.as_str());
            let caller_in = people.iter().any(|user| user == call.vm.caller.as_str());
            let given_up = call.caller_seen && !caller_in;
            call.caller_seen |= caller_in;
            given_up
        });
    }

    /// This device joins `room`'s call. Returns whether it rang here.
    pub fn answered(&self, room: &RoomId) -> bool {
        let mut rang = false;
        self.stop("answered", |call| {
            let this = call.vm.room == *room;
            rang |= this;
            this
        });
        rang
    }

    /// The user declines `room`'s call: it stops, and the notification to answer comes back.
    pub fn declined(&self, room: &RoomId) -> Option<String> {
        let mut answered = None;
        self.settle("declined", CallEnd::Declined, |call| {
            let this = call.vm.room == *room;
            if this {
                answered = Some(call.notification_id.clone());
            }
            this
        });
        answered
    }

    /// Stop everything, for a sign-out.
    pub fn clear(&self) {
        self.stop("signed out", |_| true);
    }

    /// The future that keeps the calls ringing, when one rings and none runs yet. `busy` says
    /// whether the user is in another call, where the ringtone plays only once.
    pub fn start(
        self: &Arc<Self>,
        busy: impl Fn() -> bool + MaybeSend + 'static,
    ) -> Option<impl Future<Output = ()> + MaybeSend + 'static> {
        let mut state = self.state();
        if state.running || state.calls.is_empty() {
            return None;
        }
        state.running = true;
        drop(state);
        let shared = Arc::clone(self);
        Some(async move {
            let mut first = true;
            while let Some(wait) = shared.tick() {
                if first || !busy() {
                    shared.events.play(SoundId::Ring);
                }
                first = false;
                shared.clock().sleep(wait).await;
            }
        })
    }

    /// End the calls whose time ran out. Returns how long until the next ring or end, in ms;
    /// `None` once nothing rings, and the future that asked is over.
    fn tick(&self) -> Option<u64> {
        let now = self.clock().now_ms();
        self.miss("no answer", |call| call.ends_ms <= now);
        let mut state = self.state();
        let next = state
            .calls
            .iter()
            .map(|call| call.ends_ms.saturating_sub(now))
            .min();
        state.running = next.is_some();
        drop(state);
        let ring = u64::try_from(RING_EVERY.as_millis()).unwrap_or(u64::MAX);
        next.map(|next| next.min(ring))
    }
}
