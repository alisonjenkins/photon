//! Resetting the account's identity.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::identity_reset::ResetStep;

use super::*;
use crate::client_port::IdentityResetPort;
use crate::client_port::Password;

const OPERATION: &str = "Resetting your identity";

impl IdentityResetPort for FakePort {
    fn start_identity_reset(&self) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        self.log_request("start_identity_reset");
        let answer = self.client.start_identity_reset();
        Box::pin(async move { answer.map_err(|error| map_error(OPERATION, error)) })
    }

    fn finish_identity_reset(
        &self,
        password: Option<Password>,
    ) -> BoxFuture<'static, Result<ResetStep, ClientPortError>> {
        self.log_request("finish_identity_reset");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .finish_identity_reset(password.as_ref().map(Password::expose))
                .map_err(|error| map_error(OPERATION, error))
        })
    }

    fn cancel_identity_reset(&self) -> BoxFuture<'static, ()> {
        self.log_request("cancel_identity_reset");
        Box::pin(async {})
    }

    fn renew_recovery(&self) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        let port = self.clone();
        Box::pin(async move {
            port.log_request("renew_recovery");
            port.client
                .renew_recovery()
                .map(RecoveryKey::new)
                .map_err(|error| map_error(OPERATION, error))
        })
    }
}
