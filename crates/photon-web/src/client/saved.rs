//! Messages saved for later.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::SavedMessage;
use photon_client::SavedRef;
use photon_core::client_port::SavedPort;

use super::*;

impl SavedPort for WebClientPort {
    fn saved_refs(&self) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        self.forward("Reading the saved messages", move |port| port.saved_refs())
    }

    fn saved_messages(&self) -> BoxFuture<'static, Result<Vec<SavedMessage>, ClientPortError>> {
        self.forward("Reading the saved messages", move |port| port.saved_messages())
    }

    fn set_saved(
        &self,
        id: SavedRef,
        saved: bool,
    ) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        self.forward("Saving a message", move |port| port.set_saved(id, saved))
    }
}
