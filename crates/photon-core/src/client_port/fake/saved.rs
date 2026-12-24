//! Messages saved for later.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::SavedMessage;
use photon_client::SavedRef;

use super::*;
use crate::client_port::SavedPort;

impl SavedPort for FakePort {
    fn saved_refs(&self) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        self.log_request("saved_refs");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .saved_refs()
                .await
                .map_err(|error| map_error("Reading the saved messages", error))
        })
    }

    fn saved_messages(&self) -> BoxFuture<'static, Result<Vec<SavedMessage>, ClientPortError>> {
        self.log_request("saved_messages");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .saved_messages()
                .await
                .map_err(|error| map_error("Reading the saved messages", error))
        })
    }

    fn set_saved(
        &self,
        id: SavedRef,
        saved: bool,
    ) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        self.log_request("set_saved");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_saved(&id, saved)
                .await
                .map_err(|error| map_error("Saving a message", error))
        })
    }
}
