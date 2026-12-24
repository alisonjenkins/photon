//! Resetting the account's identity.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::identity_reset;
use photon_client::identity_reset::IdentityResetError;
use photon_client::identity_reset::ResetStep;

use super::*;
use crate::client_port::IdentityResetPort;
use crate::client_port::Password;

fn failed(error: &IdentityResetError) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Resetting your identity",
        source: cause(error),
    }
}

impl IdentityResetPort for RealPort {
    fn start_identity_reset(&self) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let (step, pending) = identity_reset::start(&signed_in.client, &signed_in.session_id)
                .await
                .map_err(|error| failed(&error))?;
            if let Some(live) = inner.live().as_mut() {
                live.identity_reset = pending.map(Arc::new);
            }
            Ok(step)
        })
    }

    fn finish_identity_reset(
        &self,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let pending = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .identity_reset
                .clone();
            let Some(pending) = pending else {
                // It was given up meanwhile.
                return Ok(ResetStep::NotApproved);
            };
            pending
                .finish(password.as_ref().map(Password::expose))
                .await
                .map_err(|error| failed(&error))
        })
    }

    fn cancel_identity_reset(&self) -> BoxFuture<'static, ()> {
        let pending = self
            .inner
            .live()
            .as_mut()
            .and_then(|live| live.identity_reset.take());
        Box::pin(async move {
            if let Some(pending) = pending {
                pending.cancel().await;
            }
        })
    }

    fn renew_recovery(&self) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            identity_reset::renew_recovery(&signed_in.client, &signed_in.session_id)
                .await
                .map_err(|error| failed(&error))
        })
    }
}
