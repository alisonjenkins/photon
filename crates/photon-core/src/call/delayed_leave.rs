//! Keeping a leave with the homeserver while in a call (spec 021 T012, MSC4140).
//!
//! The homeserver sends the leave when this device stops putting it off, so after a crash or a
//! lost network the others see it go within [`LEAVE_AFTER`]. A homeserver without delayed
//! events changes nothing: the membership then stands until it expires.
//!
//! The work runs beside the call's own loop ([`HttpMembership::keep_alive`]), so a slow
//! homeserver holds back neither the join nor the controls.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::Duration;

use futures_util::future::poll_fn;
use futures_util::task::AtomicWaker;
use photon_matrixrtc::delayed_leave::{self, LeaveOf, Update, UpdateError};
use photon_matrixrtc::http::HttpPort;
use photon_platform::{BoxFuture, MaybeSend};

use super::session::{HttpMembership, MembershipPort as _};
use crate::runtime::KeyClock;

/// How long after this device last answered the homeserver sends its leave.
pub const LEAVE_AFTER: Duration = Duration::from_secs(30);

/// How often the leave is put off: two restarts can fail before the third is too late.
const RESTART_EVERY: Duration = Duration::from_secs(10);

/// The wait before a failed request is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(3);

/// The leave the homeserver holds for a membership. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct HeldLeave(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    /// Wakes [`HttpMembership::keep_alive`] as the call is joined.
    joined: AtomicWaker,
}

#[derive(Debug, Default)]
struct State {
    /// Our join was sent and our leave was not.
    in_call: bool,
    held: Option<delayed_leave::DelayedLeave>,
}

impl HeldLeave {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn join_sent(&self) {
        self.state().in_call = true;
        self.0.joined.wake();
    }

    /// The call is being left: nothing is held from now on. Returns what was.
    pub(super) fn leaving(&self) -> Option<delayed_leave::DelayedLeave> {
        let mut state = self.state();
        state.in_call = false;
        state.held.take()
    }

    fn in_call(&self) -> bool {
        self.state().in_call
    }

    fn held(&self) -> Option<delayed_leave::DelayedLeave> {
        self.state().held.clone()
    }

    async fn until_joined(&self) {
        poll_fn(|cx| {
            self.0.joined.register(cx.waker());
            if self.in_call() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl<P: HttpPort> HttpMembership<P> {
    fn leave_of(&self) -> LeaveOf<'_> {
        LeaveOf {
            homeserver: &self.homeserver,
            room_id: &self.room_id,
            user_id: &self.user_id,
            device_id: &self.device_id,
        }
    }

    /// Have the homeserver send the leave it holds, now. False when it holds none or did not.
    pub(super) async fn send_held_leave(&self) -> bool {
        let Some(held) = self.held.leaving() else {
            return false;
        };
        match delayed_leave::update(&self.port, &self.homeserver, &held.id, Update::Send).await {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "the delayed leave was not sent; leaving directly");
                false
            }
        }
    }

    /// Keeps a leave with the homeserver from the join until the leave. Never ends: run it
    /// beside the call and drop it with the call.
    pub fn keep_alive(&self, clock: Arc<dyn KeyClock>) -> BoxFuture<'static, ()>
    where
        P: Clone + MaybeSend + 'static,
    {
        let this = self.clone();
        Box::pin(async move {
            this.held.until_joined().await;
            if this.delayed_events_supported(&*clock).await {
                tracing::info!("the homeserver holds a leave in case this device goes away");
                this.keep_leave_held(&*clock).await;
            } else {
                tracing::info!("the homeserver has no delayed events; no leave after a crash");
            }
            std::future::pending::<()>().await;
        })
    }

    async fn delayed_events_supported(&self, clock: &dyn KeyClock) -> bool {
        loop {
            match delayed_leave::is_supported(&self.port, &self.homeserver).await {
                Ok(supported) => return supported,
                Err(error) => {
                    tracing::warn!(%error, "could not ask the homeserver for delayed events");
                    clock.sleep(millis(RETRY_AFTER)).await;
                }
            }
        }
    }

    async fn keep_leave_held(&self, clock: &dyn KeyClock) {
        if let Err(error) = delayed_leave::cancel_leftovers(&self.port, self.leave_of()).await {
            tracing::warn!(%error, "could not look for delayed leaves an earlier run left");
        }
        // The homeserver sent the leave while we were still in the call, and the others have
        // not been told that we are back.
        let mut announce = false;
        while self.held.in_call() {
            let done = match self.held.held() {
                Some(held) => self.restart(&held.id, &mut announce).await,
                None => self.hold().await,
            };
            if done && announce {
                announce = !self.announce_again().await;
            }
            clock.sleep(millis(self.next_wait(done && !announce))).await;
        }
    }

    /// How long until the leave needs putting off again.
    fn next_wait(&self, done: bool) -> Duration {
        let Some(held) = self.held.held().filter(|_| done) else {
            return RETRY_AFTER;
        };
        RESTART_EVERY.min(Duration::from_millis(held.delay_ms / 3))
    }

    async fn hold(&self) -> bool {
        let of = self.leave_of();
        match delayed_leave::schedule(&self.port, of, millis(LEAVE_AFTER)).await {
            Ok(held) => {
                let mut state = self.held.state();
                let in_call = state.in_call;
                if in_call {
                    state.held = Some(held);
                }
                drop(state);
                in_call
            }
            Err(error) => {
                tracing::warn!(%error, "the homeserver did not take a delayed leave");
                false
            }
        }
    }

    /// Put the held leave off. One that is gone was sent: the next round holds a new one, and
    /// then the others are told again that we are in the call.
    async fn restart(&self, id: &str, announce: &mut bool) -> bool {
        match delayed_leave::update(&self.port, &self.homeserver, id, Update::Restart).await {
            Ok(()) => true,
            Err(UpdateError::Gone) => {
                tracing::warn!("the homeserver sent our leave while we were in the call");
                *announce = true;
                self.held.state().held = None;
                self.hold().await
            }
            Err(UpdateError::Send(error)) => {
                tracing::warn!(%error, "could not put off the delayed leave");
                false
            }
        }
    }

    async fn announce_again(&self) -> bool {
        if !self.held.in_call() {
            return true;
        }
        match self.send_renewal().await {
            Ok(()) => {
                tracing::info!("told the others again that we are in the call");
                true
            }
            Err(error) => {
                tracing::warn!(%error, "could not tell the others that we are in the call");
                false
            }
        }
    }
}
