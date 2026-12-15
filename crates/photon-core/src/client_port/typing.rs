//! Typing notices.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use elementium_platform::BoxFuture;

use super::*;

/// Typing notices.
/// Part of [`ClientPort`].
pub trait TypingPort {
    /// Tell the open room `room_id` whether this account is typing. Safe to call on every
    /// keystroke; repeats are throttled further down.
    fn set_typing(
        &self,
        room_id: String,
        typing: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, typing);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Sending a typing notice",
            })
        })
    }

    /// Who else is typing in the open room, once each time it changes; `None` when it has not
    /// changed or no room is open. Never blocks.
    fn poll_typing(&self) -> Option<TypingUpdate> {
        None
    }
}

impl<T: TypingPort + ?Sized> TypingPort for std::sync::Arc<T> {
    fn set_typing(
        &self,
        room_id: String,
        typing: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_typing(room_id, typing)
    }

    fn poll_typing(&self) -> Option<TypingUpdate> {
        (**self).poll_typing()
    }
}
