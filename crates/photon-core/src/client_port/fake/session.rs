//! Signing in and out, and the session's life.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::FoundServer;

use super::*;
use crate::client_port::SessionPort;

impl SessionPort for FakePort {
    fn find_server(
        &self,
        server: String,
    ) -> BoxFuture<'static, Result<FoundServer, ClientPortError>> {
        self.log_request("find_server");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .find_server(&server)
                .await
                .map_err(|error| map_error("Finding your server", error))
        })
    }

    fn last_homeserver(&self) -> Option<String> {
        self.client.last_homeserver()
    }

    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.log_request("sign_in_password");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_in_with_password(&request.username, request.password.expose())
                .await
                .map(account)
                .map_err(|error| map_error("Signing in", error))
        })
    }

    fn sign_in_sso(
        &self,
        _request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.log_request("sign_in_sso");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_in_with_oauth()
                .await
                .map(account)
                .map_err(|error| map_error("Signing in with single sign-on", error))
        })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .restore()
                .await
                .map(account)
                .map_err(|error| map_error("Restoring the session", error))
        })
    }

    fn poll_sync_status(&self) -> Option<SyncStatus> {
        self.client.take_sync_status()
    }

    fn restart_sync(&self) -> BoxFuture<'static, ()> {
        let client = self.client.clone();
        Box::pin(async move {
            if let Err(error) = client.restart_sync().await {
                tracing::warn!(%error, "sync not restarted");
            }
        })
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("sign_out");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_out()
                .await
                .map_err(|error| map_error("Signing out", error))
        })
    }

    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        if self.client.take_session_ended() {
            Some(Box::pin(async {}))
        } else {
            None
        }
    }
}
