//! The homeserver's account page.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::ServerPageFor;
use photon_client::server_page;

use super::*;
use crate::client_port::ServerPagePort;
use crate::client_port::server_page::OPERATION;

impl ServerPagePort for RealPort {
    fn server_page(
        &self,
        what: ServerPageFor,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            server_page(&signed_in, what)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: OPERATION,
                    source: cause(&error),
                })
        })
    }
}
