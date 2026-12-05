//! Typing notices.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::TypingPort;

impl TypingPort for FakePort {
    fn set_typing(
        &self,
        room_id: String,
        typing: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_typing(&room_id, typing)
                .await
                .map_err(|error| map_error("Sending a typing notice", error))
        })
    }

    fn poll_typing(&self) -> Option<TypingUpdate> {
        let room_id = self
            .timeline
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .room_id
            .clone()?;
        let names = self.client.take_others_typing(&room_id)?;
        Some(TypingUpdate { room_id, names })
    }
}
