//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_platform::BoxFuture;

use super::messages::MessagesPort;
use super::*;

/// Threads.
/// Part of [`ClientPort`].
pub trait ThreadsPort: MessagesPort {
    /// Open the thread at the event `root` in the open room `room_id`, replacing the thread
    /// opened before. After it succeeds, [`Self::poll_thread`] yields its root then its replies.
    fn open_thread(
        &self,
        room_id: String,
        root: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, root);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Opening a thread",
            })
        })
    }

    /// The next batch of diffs for the open thread, or `None` when nothing is waiting or no
    /// thread is open. Never blocks.
    fn poll_thread(&self) -> Option<ThreadUpdate> {
        None
    }

    /// Stop following the open thread, if any.
    fn close_thread(&self) {}

    /// Send a plain-text reply into the thread at `root` in `room_id`, which must be the
    /// open thread. Resolves once it is queued.
    fn send_thread_text(
        &self,
        room_id: String,
        root: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, root, body);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Replying in a thread",
            })
        })
    }

    /// Send a text message that may mention people: to the thread at `thread_root`, as a reply
    /// to `in_reply_to`, or to the room. Ports that cannot mark mentions send the plain text.
    fn send_message(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let OutgoingText {
            room_id,
            body,
            thread_root,
            in_reply_to,
            mentions: _,
            style: _,
        } = message;
        match (thread_root, in_reply_to) {
            (Some(root), _) => self.send_thread_text(room_id, root, body),
            (None, Some(event_id)) => self.send_reply(room_id, event_id, body),
            (None, None) => self.send_text(room_id, body),
        }
    }
}

impl<T: ThreadsPort + ?Sized> ThreadsPort for std::sync::Arc<T> {
    fn open_thread(
        &self,
        room_id: String,
        root: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).open_thread(room_id, root)
    }

    fn poll_thread(&self) -> Option<ThreadUpdate> {
        (**self).poll_thread()
    }

    fn close_thread(&self) {
        (**self).close_thread();
    }

    fn send_thread_text(
        &self,
        room_id: String,
        root: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_thread_text(room_id, root, body)
    }

    fn send_message(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_message(message)
    }
}
