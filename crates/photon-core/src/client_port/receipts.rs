//! Read receipts.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_platform::BoxFuture;

use super::*;

/// Read receipts.
/// Part of [`ClientPort`].
pub trait ReceiptsPort {
    /// Send a read receipt for the latest event in the open room `room_id`. Its unread counts
    /// clear through [`Self::poll_room_list`] once the homeserver has it. A `private` one tells
    /// nobody else.
    fn mark_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, private);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Marking a room read",
            })
        })
    }
}

impl<T: ReceiptsPort + ?Sized> ReceiptsPort for std::sync::Arc<T> {
    fn mark_read(
        &self,
        room_id: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).mark_read(room_id, private)
    }
}
