//! The network-settle rule: after the host's network changes, act once it has stayed put.
//!
//! A change is heard as [`NetworkSettle::changed`], which arms a deadline [`SETTLE`] away
//! and pushes it out again on every further change. [`NetworkSettle::poll`] says whether
//! that deadline has passed. When it has, the caller restarts sync and tells the call to
//! reconnect. [`settled`] logs that moment, so every frontend reports it the same way.
//!
//! This module decides when to act, and [`Core::network_settled`] is what to do then: restart
//! sync if signed in and tell the call. A frontend only forwards the OS change and its clock.

use std::time::Duration;

use elementium_platform::BoxFuture;
use photon_api::session::SessionState;

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::client_port::SessionPort;

/// How long the network must stay unchanged before the app acts.
///
/// A switch arrives as a burst (an address goes, a route moves, the new one comes);
/// reconnecting halfway through would only have to be done again.
pub const SETTLE: Duration = Duration::from_secs(1);

/// A network change heard and not yet acted on.
///
/// Times are [`Duration`]s since any fixed start the caller picks, as long as every call
/// uses the same start.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NetworkSettle {
    /// When to act, if the network stays unchanged until then.
    due: Option<Duration>,
}

/// What [`NetworkSettle::poll`] says about the pending change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settle {
    /// No change is pending.
    Idle,
    /// A change is pending; act once this much more time has passed.
    Wait(Duration),
    /// The network has settled. The pending change is cleared, so the next poll is `Idle`.
    Settled,
}

impl NetworkSettle {
    /// Record a change at `now`. A change during the wait pushes the deadline out.
    pub const fn changed(&mut self, now: Duration) {
        self.due = Some(now.saturating_add(SETTLE));
    }

    /// Whether the network has settled by `now`.
    pub fn poll(&mut self, now: Duration) -> Settle {
        match self.due {
            None => Settle::Idle,
            Some(due) if now >= due => {
                self.due = None;
                Settle::Settled
            }
            Some(due) => Settle::Wait(due.saturating_sub(now)),
        }
    }
}

impl<P: SessionPort> Core<P> {
    /// The network has settled after a change: tell the call, which reconnects, and, if the
    /// session is signed in, restart sync over the new network. The call is told now; sync
    /// restarts when the returned future runs, so the caller runs it on its executor. With no
    /// call running the call's part is dropped, and with nobody signed in there is no sync.
    #[tracing::instrument(name = "network.settled", skip_all)]
    pub fn network_settled(&self) -> BoxFuture<'static, ()> {
        let signed_in = self.session.vm().snapshot().state == SessionState::SignedIn;
        settled(signed_in);
        self.calls.send(CallControlRequest::NetworkChanged);
        if signed_in {
            self.port.restart_sync()
        } else {
            Box::pin(async {})
        }
    }
}

/// Log that the network settled after a change and the app is reconnecting.
pub fn settled(signed_in: bool) {
    tracing::info!(
        signed_in,
        "the network settled after a change; reconnecting"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn fresh_settle_is_idle() {
        let mut settle = NetworkSettle::default();
        assert_eq!(settle.poll(ms(0)), Settle::Idle);
        assert_eq!(settle.poll(ms(5_000)), Settle::Idle);
    }

    #[test]
    fn poll_before_due_waits_for_the_exact_remainder() {
        let mut settle = NetworkSettle::default();
        settle.changed(ms(2_000));
        assert_eq!(settle.poll(ms(2_400)), Settle::Wait(ms(600)));
        assert_eq!(settle.poll(ms(2_999)), Settle::Wait(ms(1)));
    }

    #[test]
    fn poll_at_due_settles_once_then_idles() {
        let mut settle = NetworkSettle::default();
        settle.changed(ms(2_000));
        assert_eq!(settle.poll(ms(3_000)), Settle::Settled);
        assert_eq!(settle.poll(ms(3_000)), Settle::Idle);
        assert_eq!(settle.poll(ms(9_000)), Settle::Idle);
    }

    #[test]
    fn poll_after_due_settles() {
        let mut settle = NetworkSettle::default();
        settle.changed(ms(0));
        assert_eq!(settle.poll(ms(10_000)), Settle::Settled);
        assert_eq!(settle.poll(ms(10_001)), Settle::Idle);
    }

    #[test]
    fn a_change_during_the_wait_pushes_the_deadline_out() {
        let mut settle = NetworkSettle::default();
        settle.changed(ms(0));
        assert_eq!(settle.poll(ms(900)), Settle::Wait(ms(100)));
        settle.changed(ms(900));
        assert_eq!(settle.poll(ms(1_000)), Settle::Wait(ms(900)));
        assert_eq!(settle.poll(ms(1_900)), Settle::Settled);
    }

    #[test]
    fn a_huge_now_does_not_overflow() {
        let mut settle = NetworkSettle::default();
        settle.changed(Duration::MAX);
        assert_eq!(settle.poll(Duration::MAX), Settle::Settled);
        assert_eq!(settle.poll(Duration::MAX), Settle::Idle);
    }
}
