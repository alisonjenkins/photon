//! Typing notices.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_core::client_port::TypingPort;

impl TypingPort for WebClientPort {
    fn set_typing(
        &self,
        room_id: String,
        typing: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending a typing notice", move |port| {
            port.set_typing(room_id, typing)
        })
    }

    fn poll_typing(&self) -> Option<TypingUpdate> {
        self.next(|inbox| &inbox.typing)
    }
}
