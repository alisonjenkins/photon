//! Signing out: the card that asks first, and the order of it, a call left before the
//! session ends.
//!
//! The core holds the one sign-out card ([`SignOutShared`]) behind
//! [`photon_api::session::SessionApi`]. A frontend opens it with `ask_sign_out`, calls
//! `confirm_sign_out` when the user says yes and `poll_sign_out` on each frame after, and does
//! what each [`SignOutStep`] says (leave the call, sign out). The core decides, from the call
//! it publishes, whether the call must end first and when to give up waiting for it, and warns
//! on the card when signing out loses this device's encrypted history.
//!
//! Times are [`Duration`]s since any fixed start the caller picks, as long as every call uses
//! the same start, as in [`crate::network`].

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use photon_api::Observable;
use photon_api::calls::CallVm;
use photon_api::encryption::{BackupStatus, EncryptionStatus, RecoveryStatus};
use photon_api::session::SessionState;
pub use photon_api::session::{SignOutStage, SignOutStep, SignOutVm};

use crate::request_ui_wake;
use crate::settings::sections::calls::holds_call;

/// How long to wait for a call to end before signing out anyway.
pub const LEAVE_CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Where one sign-out stands, with the time the call leaving started.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Flow {
    #[default]
    Asking,
    LeavingCall {
        since: Duration,
    },
    Sent,
}

impl Flow {
    const fn stage(self) -> SignOutStage {
        match self {
            Self::Asking => SignOutStage::Asking,
            Self::LeavingCall { .. } => SignOutStage::LeavingCall,
            Self::Sent => SignOutStage::SigningOut,
        }
    }

    fn confirm(&mut self, now: Duration, call: &CallVm) -> SignOutStep {
        if *self != Self::Asking {
            return SignOutStep::Idle;
        }
        if holds_call(call) {
            tracing::info!("leaving the call before signing out");
            *self = Self::LeavingCall { since: now };
            SignOutStep::LeaveCall
        } else {
            *self = Self::Sent;
            SignOutStep::SignOut
        }
    }

    fn poll(&mut self, now: Duration, call: &CallVm) -> SignOutStep {
        let Self::LeavingCall { since } = *self else {
            return SignOutStep::Idle;
        };
        let waited = now.saturating_sub(since);
        let left = !holds_call(call);
        if left || waited >= LEAVE_CALL_TIMEOUT {
            if !left {
                tracing::warn!(?waited, "the call did not end in time; signing out anyway");
            }
            *self = Self::Sent;
            SignOutStep::SignOut
        } else {
            SignOutStep::Wait(LEAVE_CALL_TIMEOUT.saturating_sub(waited))
        }
    }
}

/// Whether signing out loses this device's encrypted history.
///
/// True unless recovery is set up and the keys are backed up, all of them as far as is known.
/// Not knowing whether there is a backup counts as losing it.
#[must_use]
pub fn loses_history(status: Option<&EncryptionStatus>) -> bool {
    !status.is_some_and(|status| {
        status.recovery == RecoveryStatus::Enabled
            && match status.backup {
                BackupStatus::Disabled | BackupStatus::Locked { .. } => false,
                BackupStatus::Enabled { left, .. } => left.is_none_or(|left| left == 0),
                BackupStatus::Restoring { .. } => true,
            }
    })
}

#[derive(Debug)]
struct Card {
    /// `None` while the card is closed.
    flow: Option<Flow>,
    loses_history: bool,
    signed_in: bool,
}

/// The core's one sign-out card, published as [`SignOutVm`] while it is open.
#[derive(Debug)]
pub struct SignOutShared {
    card: Mutex<Card>,
    vm: Observable<Option<SignOutVm>>,
}

impl Default for SignOutShared {
    fn default() -> Self {
        Self::new()
    }
}

impl SignOutShared {
    /// A closed card, before anyone signed in, warning until encryption is known.
    #[must_use]
    pub fn new() -> Self {
        Self {
            card: Mutex::new(Card {
                flow: None,
                loses_history: true,
                signed_in: false,
            }),
            vm: Observable::new(None, request_ui_wake),
        }
    }

    /// The published card.
    #[must_use]
    pub const fn vm(&self) -> &Observable<Option<SignOutVm>> {
        &self.vm
    }

    /// Open the card, asking. Ignored unless signed in, or while it is open.
    pub fn open(&self) {
        self.change(|card| {
            if card.signed_in && card.flow.is_none() {
                card.flow = Some(Flow::Asking);
            }
        });
    }

    /// Close the card while it still asks.
    pub fn keep(&self) {
        self.change(|card| {
            if card.flow == Some(Flow::Asking) {
                card.flow = None;
            }
        });
    }

    /// The user said yes at `now`, with `call` the call the core shows.
    #[tracing::instrument(name = "sign_out.confirm", skip_all)]
    pub fn confirm(&self, now: Duration, call: &CallVm) -> SignOutStep {
        self.step(|flow| flow.confirm(now, call))
    }

    /// The next step at `now` while `call` ends.
    #[tracing::instrument(name = "sign_out.poll", skip_all)]
    pub fn poll(&self, now: Duration, call: &CallVm) -> SignOutStep {
        self.step(|flow| flow.poll(now, call))
    }

    /// Encryption is now `status`: the card warns while it loses history.
    pub fn encryption(&self, status: Option<&EncryptionStatus>) {
        let loses = loses_history(status);
        self.change(|card| card.loses_history = loses);
    }

    /// The session is now `state`. The card closes once nobody is signed in, or another
    /// sign-in starts.
    pub fn session(&self, state: &SessionState) {
        self.change(|card| {
            card.signed_in = *state == SessionState::SignedIn;
            if !matches!(state, SessionState::SignedIn | SessionState::SigningOut) {
                card.flow = None;
            }
        });
    }

    fn step(&self, advance: impl FnOnce(&mut Flow) -> SignOutStep) -> SignOutStep {
        let mut step = SignOutStep::Idle;
        self.change(|card| {
            if let Some(flow) = card.flow.as_mut() {
                step = advance(flow);
            }
        });
        step
    }

    fn change(&self, edit: impl FnOnce(&mut Card)) {
        let mut card = self.card.lock().unwrap_or_else(PoisonError::into_inner);
        let before = shown(&card);
        edit(&mut card);
        let after = shown(&card);
        drop(card);
        if after != before {
            self.vm.publish(after);
        }
    }
}

fn shown(card: &Card) -> Option<SignOutVm> {
    card.flow.map(|flow| SignOutVm {
        stage: flow.stage(),
        loses_history: card.loses_history,
    })
}
