//! The homeserver's account page.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::ServerPageFor;

use super::*;
use crate::client_port::ServerPagePort;
use crate::client_port::server_page::OPERATION;

impl ServerPagePort for FakePort {
    fn server_page(
        &self,
        what: ServerPageFor,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        self.log_request("server_page");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .server_page(what)
                .await
                .map_err(|error| map_error(OPERATION, error))
        })
    }
}
