//! Typing notices.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::TypingPort;

impl TypingPort for RealPort {
    fn set_typing(
        &self,
        room_id: String,
        typing: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = room_sender(inner.live().as_ref(), &room_id)?;
            sender
                .set_typing(typing)
                .await
                .map_err(|error| map_timeline("Sending a typing notice", &room_id, &error))
        })
    }

    fn poll_typing(&self) -> Option<TypingUpdate> {
        self.inner.live().as_mut()?.timeline.as_mut()?.typing()
    }
}
