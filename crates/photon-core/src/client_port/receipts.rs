//! Read receipts.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use elementium_platform::BoxFuture;

use super::*;

/// Read receipts.
/// Part of [`ClientPort`].
pub trait ReceiptsPort {
    /// Send a read receipt for the latest event in the open room `room_id`. Its unread counts
    /// clear through [`Self::poll_room_list`] once the homeserver has it.
    fn mark_read(&self, room_id: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(room_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Marking a room read",
            })
        })
    }
}
