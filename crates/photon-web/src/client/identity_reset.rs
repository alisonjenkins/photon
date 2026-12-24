//! Resetting the account's identity.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_client::identity_reset::ResetStep;
use photon_core::client_port::IdentityResetPort;
use photon_core::client_port::Password;

const OPERATION: &str = "Resetting your identity";

impl IdentityResetPort for WebClientPort {
    fn start_identity_reset(&self) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        self.forward(OPERATION, |port| port.start_identity_reset())
    }

    fn finish_identity_reset(
        &self,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        self.forward(OPERATION, move |port| port.finish_identity_reset(password))
    }

    fn cancel_identity_reset(&self) -> BoxFuture<'static, ()> {
        let cancel = self.forward(OPERATION, |port| {
            let cancel = port.cancel_identity_reset();
            Box::pin(async move {
                cancel.await;
                Ok(())
            })
        });
        Box::pin(async move {
            if let Err(error) = cancel.await {
                tracing::debug!(%error, "identity reset not given up");
            }
        })
    }

    fn renew_recovery(&self) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        self.forward(OPERATION, |port| port.renew_recovery())
    }
}
