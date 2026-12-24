//! Resetting the account's identity.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::identity_reset::ResetStep;
use photon_platform::BoxFuture;

use super::*;

/// Resetting the account's identity.
/// Part of [`ClientPort`].
pub trait IdentityResetPort {
    /// Start giving the account a new identity.
    fn start_identity_reset(&self) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        unsupported()
    }

    /// Go on with the reset that was started, with the account's password, or by waiting for
    /// the homeserver's web page.
    fn finish_identity_reset(
        &self,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        drop(password);
        unsupported()
    }

    /// Give up on the reset that was started. The new identity never comes into use.
    fn cancel_identity_reset(&self) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    /// Replace the key backup and the recovery key after a reset. The key returned is the only
    /// copy.
    fn renew_recovery(&self) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        unsupported()
    }
}

fn unsupported<T>() -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async {
        Err(ClientPortError::Unsupported {
            operation: "Resetting your identity",
        })
    })
}

impl<T: IdentityResetPort + ?Sized> IdentityResetPort for std::sync::Arc<T> {
    fn start_identity_reset(&self) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        (**self).start_identity_reset()
    }

    fn finish_identity_reset(
        &self,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        (**self).finish_identity_reset(password)
    }

    fn cancel_identity_reset(&self) -> BoxFuture<'static, ()> {
        (**self).cancel_identity_reset()
    }

    fn renew_recovery(&self) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        (**self).renew_recovery()
    }
}
