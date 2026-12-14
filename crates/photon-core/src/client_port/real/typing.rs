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
            let sender = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .timeline
                .as_ref()
                .filter(|open| open.room_id == room_id)
                .map(|open| open.sender.clone());
            let sender = sender.ok_or_else(|| ClientPortError::UnknownRoom {
                room_id: room_id.clone(),
            })?;
            sender
                .set_typing(typing)
                .await
                .map_err(|error| map_timeline("Sending a typing notice", &room_id, &error))
        })
    }

    fn poll_typing(&self) -> Option<TypingUpdate> {
        let mut live = self.inner.live();
        let open = live.as_mut()?.timeline.as_mut()?;
        let names = open.typing.try_latest()?;
        let room_id = open.room_id.clone();
        drop(live);
        Some(TypingUpdate { room_id, names })
    }
}
