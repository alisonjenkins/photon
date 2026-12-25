//! Read receipts.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::ReceiptsPort;

impl ReceiptsPort for RealPort {
    fn mark_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = room_sender(inner.live().as_ref(), &room_id)?;
            sender
                .mark_read(private)
                .await
                .map(drop)
                .map_err(|error| map_timeline("Marking a room read", &room_id, &error))
        })
    }
}
