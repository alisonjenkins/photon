//! Signing in and out, and the session's life.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_client::PhoneStep;

use super::*;
use photon_client::SyncStatus;
use photon_core::client_port::SessionPort;

impl SessionPort for WebClientPort {
    fn find_server(
        &self,
        server: String,
    ) -> BoxFuture<'static, Result<photon_client::FoundServer, ClientPortError>> {
        self.forward("Finding your server", move |port| port.find_server(server))
    }

    fn last_homeserver(&self) -> Option<String> {
        self.last_homeserver.clone()
    }

    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.forward("Signing in", move |port| port.sign_in_password(request))
    }

    fn sign_in_sso(
        &self,
        request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.forward("Signing in with single sign-on", move |port| {
            port.sign_in_sso(request)
        })
    }

    fn sign_in_with_phone(
        &self,
        homeserver: String,
        steps: UnboundedSender<PhoneStep>,
        digits: UnboundedReceiver<u8>,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.forward("Signing in with a phone", move |port| {
            port.sign_in_with_phone(homeserver, steps, digits)
        })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.forward("Restoring the session", |port| port.restore_session())
    }

    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        self.here()?.poll_session_ended()
    }

    fn poll_sync_status(&self) -> Option<SyncStatus> {
        self.here()?.poll_sync_status()
    }

    fn restart_sync(&self) -> BoxFuture<'static, ()> {
        match self.here() {
            Some(port) => port.restart_sync(),
            None => Box::pin(async {}),
        }
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Signing out", |port| port.sign_out())
    }
}
