//! The order of signing out: a call is left first, then the session ends.
//!
//! A frontend asks the user first, then drives a [`SignOutFlow`]: [`SignOutFlow::confirm`] when
//! the user says yes, and [`SignOutFlow::poll`] on each frame until it says to sign out. The
//! flow decides, from the call the core shows, whether the call must end first and when to
//! give up waiting for it; the frontend does what it says (send `Leave`, sign out).
//!
//! Times are [`Duration`]s since any fixed start the caller picks, as long as every call uses
//! the same start, as in [`crate::network`].

use std::time::Duration;

use elementium_client::{BackupStatus, EncryptionStatus, RecoveryStatus};
use photon_api::calls::CallVm;

use crate::settings::sections::calls::holds_call;

/// How long to wait for a call to end before signing out anyway.
pub const LEAVE_CALL_TIMEOUT: Duration = Duration::from_secs(5);

/// Where a sign-out stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SignOutStage {
    /// Asking the user; nothing has been decided.
    #[default]
    Asking,
    /// Waiting for the call to end; `since` is the time the user said yes.
    LeavingCall { since: Duration },
    /// The sign-out has been handed to the caller.
    Sent,
}

/// What the caller does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutStep {
    /// Nothing: not asked yet, or already handed over.
    Idle,
    /// Send `CallControlRequest::Leave`, then poll until the call has ended.
    LeaveCall,
    /// The call has not ended; poll again after this much more time.
    Wait(Duration),
    /// Sign out now.
    SignOut,
}

/// One sign-out, from the question to the hand-over. [`Self::default`] is the question.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SignOutFlow {
    stage: SignOutStage,
}

impl SignOutFlow {
    #[must_use]
    pub const fn stage(&self) -> SignOutStage {
        self.stage
    }

    /// Whether the user can still change their mind.
    #[must_use]
    pub const fn is_asking(&self) -> bool {
        matches!(self.stage, SignOutStage::Asking)
    }

    /// The user said yes at `now`. A held call is left first; with none, sign out at once.
    /// Ignored unless still asking, so a second yes starts nothing twice.
    #[tracing::instrument(name = "sign_out.confirm", skip_all)]
    pub fn confirm(&mut self, now: Duration, call: &CallVm) -> SignOutStep {
        if !self.is_asking() {
            return SignOutStep::Idle;
        }
        if holds_call(call) {
            tracing::info!("leaving the call before signing out");
            self.stage = SignOutStage::LeavingCall { since: now };
            SignOutStep::LeaveCall
        } else {
            self.stage = SignOutStage::Sent;
            SignOutStep::SignOut
        }
    }

    /// What to do at `now` while the call ends: sign out once it has, or once it has had
    /// [`LEAVE_CALL_TIMEOUT`] to.
    #[tracing::instrument(name = "sign_out.poll", skip_all)]
    pub fn poll(&mut self, now: Duration, call: &CallVm) -> SignOutStep {
        let SignOutStage::LeavingCall { since } = self.stage else {
            return SignOutStep::Idle;
        };
        let waited = now.saturating_sub(since);
        let left = !holds_call(call);
        if left || waited >= LEAVE_CALL_TIMEOUT {
            if !left {
                tracing::warn!(?waited, "the call did not end in time; signing out anyway");
            }
            self.stage = SignOutStage::Sent;
            SignOutStep::SignOut
        } else {
            SignOutStep::Wait(LEAVE_CALL_TIMEOUT.saturating_sub(waited))
        }
    }
}

/// Whether signing out loses this device's encrypted history: true unless recovery is set up
/// and the keys are backed up. Not knowing counts as losing it.
#[must_use]
pub fn loses_history(status: Option<&EncryptionStatus>) -> bool {
    !status.is_some_and(|status| {
        status.recovery == RecoveryStatus::Enabled
            && !matches!(status.backup, BackupStatus::Disabled)
    })
}
