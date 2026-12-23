//! Resetting the account's identity (its cross-signing keys), for someone who lost their
//! recovery key and every other session.
//!
//! The SDK's own `reset_identity` deletes the key backup before the homeserver has asked who
//! is there, so a reset the user then gives up on costs them the backup. Here nothing is
//! deleted until the new identity is in place: [`start`], then [`PendingReset::finish`] when
//! the homeserver wants proof, and only then [`renew_recovery`].

use matrix_sdk::Client;
use matrix_sdk::encryption::{CrossSigningResetAuthType, CrossSigningResetHandle};
use matrix_sdk::ruma::api::client::uiaa;

use crate::recovery::{self, RecoveryKey};
use crate::{CorrelationId, RecoverySetupError};

/// Where a reset stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResetStep {
    /// The account has a new identity, and this session is verified with it.
    Done,
    /// The homeserver wants the account's password first; nothing was changed.
    NeedsPassword,
    /// The password was wrong; nothing was changed.
    WrongPassword,
    /// The user must approve it on this web page of the homeserver; nothing was changed.
    OnWebsite(String),
    /// It was given up, or not approved in time; nothing was changed.
    NotApproved,
    /// The homeserver wants a proof of identity that Photon cannot give.
    NotOffered,
}

/// Why the identity could not be reset.
#[derive(Debug, thiserror::Error)]
pub enum IdentityResetError {
    #[error("resetting the account's identity")]
    Reset(#[source] matrix_sdk::Error),
    #[error("reading the account's identity from the local store")]
    Identity(#[source] matrix_sdk::Error),
    #[error("removing the old key backup")]
    OldBackup(#[source] matrix_sdk::Error),
    #[error("making a new recovery key")]
    Recovery(#[source] RecoverySetupError),
}

/// A reset that waits for the homeserver to know who asks.
#[derive(Debug)]
pub struct PendingReset {
    client: Client,
    session_id: CorrelationId,
    handle: CrossSigningResetHandle,
    /// The identity before, to tell a reset from one given up.
    before: Option<String>,
}

/// Start giving the account a new identity. Where the homeserver asks for no proof, this is
/// all of it; otherwise the answer says what it wants and carries the reset to go on with.
///
/// # Errors
/// [`IdentityResetError`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "identity_reset.start", skip_all, fields(session_id = %session_id))]
pub async fn start(
    client: &Client,
    session_id: &CorrelationId,
) -> Result<(ResetStep, Option<PendingReset>), IdentityResetError> {
    let before = identity(client).await?;
    let handle = client
        .encryption()
        .reset_cross_signing()
        .await
        .map_err(IdentityResetError::Reset)?;
    let Some(handle) = handle else {
        tracing::info!("identity reset; the homeserver asked for no proof");
        return Ok((ResetStep::Done, None));
    };
    let step = match handle.auth_type() {
        // The page is opened in the user's browser, so only a web page will do.
        CrossSigningResetAuthType::OAuth(page) if page.approval_url.scheme() == "https" => {
            ResetStep::OnWebsite(page.approval_url.to_string())
        }
        CrossSigningResetAuthType::Uiaa(wanted) if takes_password(wanted.auth_info()) => {
            ResetStep::NeedsPassword
        }
        CrossSigningResetAuthType::OAuth(_) | CrossSigningResetAuthType::Uiaa(_) => {
            tracing::info!("the homeserver wants a proof that Photon cannot give");
            handle.cancel().await;
            return Ok((ResetStep::NotOffered, None));
        }
    };
    let pending = PendingReset {
        client: client.clone(),
        session_id: session_id.clone(),
        handle,
        before,
    };
    Ok((step, Some(pending)))
}

impl PendingReset {
    /// Go on with the account's `password`, or wait up to two minutes for the user to approve
    /// the reset on the homeserver's web page.
    ///
    /// # Errors
    /// [`IdentityResetError`] when the homeserver refuses or cannot be reached.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
        )
    )]
    #[tracing::instrument(name = "identity_reset.finish", skip_all, fields(session_id = %self.session_id))]
    pub async fn finish(&self, password: Option<&str>) -> Result<ResetStep, IdentityResetError> {
        let proof = match self.handle.auth_type() {
            CrossSigningResetAuthType::OAuth(page) => page.as_auth_data(),
            CrossSigningResetAuthType::Uiaa(wanted) => {
                let (Some(password), Some(user)) = (password, self.client.user_id()) else {
                    return Ok(ResetStep::NeedsPassword);
                };
                let user =
                    uiaa::UserIdentifier::Matrix(uiaa::MatrixUserIdentifier::new(user.to_string()));
                wanted.as_password_auth_data(user, password.to_owned())
            }
        };
        match self.handle.auth(proof).await {
            Ok(()) => {}
            Err(matrix_sdk::Error::Timeout) => {
                tracing::info!("identity reset not approved in time");
                self.handle.cancel().await;
                return Ok(ResetStep::NotApproved);
            }
            // Asked for the same proof again: this one did not do.
            Err(error) if error.as_uiaa_response().is_some() => {
                return Ok(ResetStep::WrongPassword);
            }
            Err(error) => return Err(IdentityResetError::Reset(error)),
        }
        // The SDK answers `Ok` to a reset that was cancelled too.
        if identity(&self.client).await? == self.before {
            tracing::info!("identity reset given up");
            return Ok(ResetStep::NotApproved);
        }
        tracing::info!("identity reset");
        Ok(ResetStep::Done)
    }

    /// Give up: a running [`Self::finish`] ends with [`ResetStep::NotApproved`], unless the
    /// homeserver has already taken the new identity.
    pub async fn cancel(&self) {
        self.handle.cancel().await;
    }
}

/// After a reset: delete the old key backup, which nobody has the key of, start a new one with
/// the room keys this session holds, and return the new recovery key, the only copy.
///
/// # Errors
/// [`IdentityResetError::OldBackup`] or [`IdentityResetError::Recovery`]. The identity stays
/// reset, and recovery can be set up again.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "identity_reset.renew_recovery", skip_all, fields(session_id = %session_id))]
pub async fn renew_recovery(
    client: &Client,
    session_id: &CorrelationId,
) -> Result<RecoveryKey, IdentityResetError> {
    client
        .encryption()
        .backups()
        .disable_and_delete()
        .await
        .map_err(IdentityResetError::OldBackup)?;
    recovery::setup(client, session_id, None)
        .await
        .map_err(IdentityResetError::Recovery)
}

/// The account's identity as this session knows it: its public master key.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn identity(client: &Client) -> Result<Option<String>, IdentityResetError> {
    let Some(own) = client.user_id() else {
        return Ok(None);
    };
    let identity = client
        .encryption()
        .get_user_identity(own)
        .await
        .map_err(|error| IdentityResetError::Identity(error.into()))?;
    Ok(identity.and_then(|identity| {
        let key = identity.master_key().get_first_key()?;
        Some(key.to_base64())
    }))
}

/// Whether the password alone is one of the ways to prove who asks.
fn takes_password(wanted: &uiaa::UiaaInfo) -> bool {
    wanted
        .flows
        .iter()
        .any(|flow| *flow.stages == [uiaa::AuthType::Password])
}
