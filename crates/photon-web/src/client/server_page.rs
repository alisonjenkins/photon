//! The homeserver's account page.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::ServerPageFor;
use photon_core::client_port::ServerPagePort;

use super::*;

impl ServerPagePort for WebClientPort {
    fn server_page(
        &self,
        what: ServerPageFor,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        self.forward("Asking for your server's account page", move |port| {
            port.server_page(what)
        })
    }
}
