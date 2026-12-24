//! What became of a call this account started: it rings, was declined or nobody answered.
//!
//! Only a chat between two people rings, so only such a call is followed here. It is over once
//! the other person is in the call, or the user leaves it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::ringing::{OutgoingCallVm, OutgoingState};
use photon_api::sounds::SoundId;
use photon_api::{Observable, RoomId, UserId};
use photon_platform::MaybeSend;

use crate::events::Events;
use crate::request_ui_wake;
use crate::runtime::KeyClock;

/// How often the caller hears that it rings.
pub const RINGBACK_EVERY: Duration = Duration::from_secs(4);
/// How long a call rings before nobody has answered: how long the other side is asked to ring.
pub const RINGS_FOR: Duration = Duration::from_secs(30);

/// The call this account started, for as long as only the user is in it.
pub struct OutgoingCall {
    vm: Observable<Option<OutgoingCallVm>>,
    /// Counts the calls, so what follows an earlier one stops. Held while publishing.
    call: Mutex<u64>,
    events: Arc<Events>,
}

impl std::fmt::Debug for OutgoingCall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutgoingCall")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl OutgoingCall {
    #[must_use]
    pub fn new(events: Arc<Events>) -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            call: Mutex::default(),
            events,
        }
    }

    pub const fn vm(&self) -> &Observable<Option<OutgoingCallVm>> {
        &self.vm
    }

    fn call(&self) -> MutexGuard<'_, u64> {
        self.call.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The call in `room` rings for `name`. The future plays the ringing tone until that is
    /// over, timed by `clock`, or `held` says that the call itself is.
    pub fn rings(
        self: &Arc<Self>,
        room: RoomId,
        name: Arc<str>,
        clock: Arc<dyn KeyClock + Send + Sync>,
        held: impl Fn() -> bool + MaybeSend + 'static,
    ) -> impl Future<Output = ()> + MaybeSend + 'static {
        let mut call = self.call();
        *call = call.wrapping_add(1);
        let this = *call;
        self.vm.publish(Some(OutgoingCallVm {
            room,
            name,
            state: OutgoingState::Ringing,
        }));
        drop(call);
        let shared = Arc::clone(self);
        async move {
            let every = u64::try_from(RINGBACK_EVERY.as_millis()).unwrap_or(u64::MAX);
            let rings_for = u64::try_from(RINGS_FOR.as_millis()).unwrap_or(u64::MAX);
            let ends = clock.now_ms().saturating_add(rings_for);
            while shared.still_rings(this) {
                if !held() {
                    shared.over();
                    return;
                }
                let left = ends.saturating_sub(clock.now_ms());
                if left == 0 {
                    shared.settle(this, OutgoingState::NoAnswer);
                    return;
                }
                shared.events.play(SoundId::Ringback);
                clock.sleep(left.min(every)).await;
            }
        }
    }

    fn still_rings(&self, this: u64) -> bool {
        let call = self.call();
        let rings = *call == this && self.is_ringing();
        drop(call);
        rings
    }

    fn is_ringing(&self) -> bool {
        let shown = self.vm.snapshot();
        matches!(&*shown, Some(call) if call.state == OutgoingState::Ringing)
    }

    /// The call `this` ended up in `state`, unless something else became of it first.
    fn settle(&self, this: u64, state: OutgoingState) {
        let call = self.call();
        if *call == this && self.is_ringing() {
            let next = self.vm.snapshot().as_ref().clone();
            tracing::info!(?state, "the call this account started stopped ringing");
            self.vm.publish(next.map(|shown| OutgoingCallVm { state, ..shown }));
        }
        drop(call);
    }

    /// The other person declined the call in `room`.
    pub fn declined(&self, room: &str) {
        let this = *self.call();
        let ours = matches!(&*self.vm.snapshot(), Some(call) if call.room.as_str() == room);
        if ours {
            self.settle(this, OutgoingState::Declined);
        }
    }

    /// Follow who is in the room's call: `people` gives the user ids of a room's. The other
    /// person joining answers it, however late.
    pub fn follow(&self, me: &UserId, people: impl Fn(&str) -> Vec<String>) {
        let answered = self.vm.snapshot().as_ref().as_ref().is_some_and(|call| {
            let people = people(call.room.as_str());
            people.iter().any(|user| user != me.as_str())
        });
        if answered {
            self.over();
        }
    }

    /// The user left the call, or joins another.
    pub fn over(&self) {
        let mut call = self.call();
        *call = call.wrapping_add(1);
        if self.vm.snapshot().is_some() {
            self.vm.publish(None);
        }
        drop(call);
    }
}
