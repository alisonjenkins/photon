//! Resetting the account's identity in the fake.

use super::{FakeClient, FakeError, Operation};
use crate::identity_reset::ResetStep;
use crate::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};

/// How the fake homeserver has an identity reset proven.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ResetBy {
    /// With the account's password ([`FakeClient::with_account`]).
    #[default]
    Password,
    /// Not at all.
    Nothing,
    /// On this web page, which then says yes or not.
    Website { page: String, approves: bool },
    /// With something Photon cannot give.
    Other,
}

impl FakeClient {
    /// Have identity resets proven this way.
    #[must_use]
    pub fn with_identity_reset(self, by: ResetBy) -> Self {
        self.state().identity_reset = by;
        self
    }

    /// Start a reset, which [`Self::with_identity_reset`] says how to prove.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    pub fn start_identity_reset(&self) -> Result<ResetStep, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ResetIdentity)?;
        Self::signed_in(&state, Operation::ResetIdentity)?;
        Ok(match &state.identity_reset {
            ResetBy::Password => ResetStep::NeedsPassword,
            ResetBy::Nothing => ResetStep::Done,
            ResetBy::Website { page, .. } => ResetStep::OnWebsite(page.clone()),
            ResetBy::Other => ResetStep::NotOffered,
        })
    }

    /// Prove who asks.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    pub fn finish_identity_reset(&self, password: Option<&str>) -> Result<ResetStep, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ResetIdentity)?;
        Self::signed_in(&state, Operation::ResetIdentity)?;
        let right = state.password.as_ref().map(|(_, own)| own.as_str()) == password;
        Ok(match state.identity_reset {
            ResetBy::Password if !right => ResetStep::WrongPassword,
            ResetBy::Website {
                approves: false, ..
            } => ResetStep::NotApproved,
            _ => ResetStep::Done,
        })
    }

    /// The new recovery key after a reset; the old one stops working.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    pub fn renew_recovery(&self) -> Result<String, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::RenewRecovery)?;
        Self::signed_in(&state, Operation::RenewRecovery)?;
        let key = "EsTj reset 1111 2222 3333 4444 5555 6666 7777 8888".to_owned();
        state.recovery_key = Some(key.clone());
        state.recovery_passphrase = None;
        state.status = EncryptionStatus {
            recovery: RecoveryStatus::Enabled,
            backup: BackupStatus::Enabled {
                version: Some("2".to_owned()),
            },
            older_history: OlderHistory::Available,
        };
        drop(state);
        Ok(key)
    }
}
