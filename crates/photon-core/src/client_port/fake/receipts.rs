//! Read receipts.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::ReceiptsPort;

impl ReceiptsPort for FakePort {
    fn mark_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Marking a room read";
        let client = self.client.clone();
        let diffs = Arc::clone(&self.diffs);
        Box::pin(async move {
            client
                .mark_read(&room_id, private)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let rooms = client
                .room_list()
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            // The real room list reports the room again once its counts change.
            if let Some((index, value)) = rooms
                .into_iter()
                .enumerate()
                .find(|(_, room)| room.room_id == room_id)
            {
                diffs
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push_back(vec![ListDiff::Set { index, value }]);
            }
            Ok(())
        })
    }
}
