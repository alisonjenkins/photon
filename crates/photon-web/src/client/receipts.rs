//! Read receipts.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_core::client_port::ReceiptsPort;

impl ReceiptsPort for WebClientPort {
    fn mark_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Marking a room read", move |port| port.mark_read(room_id, private))
    }
}
