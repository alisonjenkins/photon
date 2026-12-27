//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::RoomForum;
use photon_client::ThreadsPage;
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

    /// A page of the threads of the room `room_id`, the one with the newest reply first; with
    /// `mine`, only those this account took part in.
    fn threads(
        &self,
        room_id: String,
        mine: bool,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ThreadsPage, ClientPortError>> {
        let _ = (room_id, mine, from);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Listing the threads",
            })
        })
    }

    /// Whether the room `room_id` is a forum, and its newest threads. With `known`, waits
    /// until that differs.
    fn forum(
        &self,
        room_id: String,
        known: Option<RoomForum>,
    ) -> BoxFuture<'static, Result<RoomForum, ClientPortError>> {
        drop((room_id, known));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading whether the room is a forum",
            })
        })
    }

    /// Make the room `room_id` a forum, or a chat again.
    fn set_forum(
        &self,
        room_id: String,
        on: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, on);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Making the room a forum",
            })
        })
    }

    /// Mark the open or the kept thread, at `root` in the room `room_id`, read up to its newest
    /// reply. With `private`, nobody else is told.
    fn mark_thread_read(
        &self,
        room_id: String,
        root: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, root, private);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Marking a thread read",
            })
        })
    }

    /// Stop following the open thread, if any.
    fn close_thread(&self) {}

    /// Whether rooms opened from now on have the replies in their threads among their other
    /// messages too.
    fn show_replies_in_rooms(&self, show: bool) {
        let _ = show;
    }

    /// Keep the open thread as the one [`Self::poll_kept_thread`] follows, in place of any kept
    /// before, whichever room or thread opens next. False when none is open, or the port keeps
    /// none.
    fn keep_thread(&self) -> bool {
        false
    }

    /// As [`Self::poll_thread`], of the kept thread.
    fn poll_kept_thread(&self) -> Option<ThreadUpdate> {
        None
    }

    /// Stop following the kept thread, if any.
    fn let_go_of_thread(&self) {}

    /// Send a plain-text reply into the thread at `root` in `room_id`, which must be the
    /// open thread or the kept one. Resolves once it is queued.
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

    fn threads(
        &self,
        room_id: String,
        mine: bool,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ThreadsPage, ClientPortError>> {
        (**self).threads(room_id, mine, from)
    }

    fn forum(
        &self,
        room_id: String,
        known: Option<RoomForum>,
    ) -> BoxFuture<'static, Result<RoomForum, ClientPortError>> {
        (**self).forum(room_id, known)
    }

    fn set_forum(
        &self,
        room_id: String,
        on: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_forum(room_id, on)
    }

    fn mark_thread_read(
        &self,
        room_id: String,
        root: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).mark_thread_read(room_id, root, private)
    }

    fn close_thread(&self) {
        (**self).close_thread();
    }

    fn show_replies_in_rooms(&self, show: bool) {
        (**self).show_replies_in_rooms(show);
    }

    fn keep_thread(&self) -> bool {
        (**self).keep_thread()
    }

    fn poll_kept_thread(&self) -> Option<ThreadUpdate> {
        (**self).poll_kept_thread()
    }

    fn let_go_of_thread(&self) {
        (**self).let_go_of_thread();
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
