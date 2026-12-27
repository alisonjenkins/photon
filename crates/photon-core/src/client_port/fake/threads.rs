//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::RoomForum;
use photon_client::ThreadsPage;

use super::*;
use crate::client_port::{MessagesPort, ThreadsPort};

impl ThreadsPort for FakePort {
    fn send_message(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message.clone());
        let OutgoingText {
            room_id,
            body,
            thread_root,
            in_reply_to,
            ..
        } = message;
        match (thread_root, in_reply_to) {
            (Some(root), _) => self.send_thread_text(room_id, root, body),
            (None, Some(event_id)) => self.send_reply(room_id, event_id, body),
            (None, None) => self.send_text(room_id, body),
        }
    }

    fn open_thread(
        &self,
        room_id: String,
        root: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let thread = Arc::clone(&self.thread);
        Box::pin(async move {
            let items = client
                .open_thread(&room_id, &root)
                .await
                .map_err(|error| map_error("Opening the thread", error))?;
            *thread.lock().unwrap_or_else(PoisonError::into_inner) = OpenThread {
                open: Some((room_id, root)),
                diffs: VecDeque::from([vec![ListDiff::Reset { values: items }]]),
            };
            Ok(())
        })
    }

    fn threads(
        &self,
        room_id: String,
        mine: bool,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ThreadsPage, ClientPortError>> {
        self.log_request("threads");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .threads(&room_id, mine, from)
                .await
                .map_err(|error| map_error("Listing the threads", error))
        })
    }

    /// Waits for nothing, like [`Self::pins`].
    fn forum(
        &self,
        room_id: String,
        known: Option<RoomForum>,
    ) -> BoxFuture<'static, Result<RoomForum, ClientPortError>> {
        const OPERATION: &str = "Reading whether the room is a forum";
        let client = self.client.clone();
        Box::pin(async move {
            let forum = client
                .forum(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            if known.as_ref() == Some(&forum) {
                return Err(ClientPortError::Unsupported {
                    operation: OPERATION,
                });
            }
            Ok(forum)
        })
    }

    fn set_forum(
        &self,
        room_id: String,
        on: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("set_forum");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_forum(&room_id, on)
                .await
                .map_err(|error| map_error("Making the room a forum", error))
        })
    }

    fn mark_thread_read(
        &self,
        room_id: String,
        root: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request(if private {
            "mark_thread_read privately"
        } else {
            "mark_thread_read"
        });
        self.edit_unread_threads(|threads| {
            threads.get_mut(&room_id).is_some_and(|roots| roots.remove(&root))
        });
        let client = self.client.clone();
        Box::pin(async move {
            client.mark_thread_read(&room_id, &root).await;
            Ok(())
        })
    }

    fn poll_thread(&self) -> Option<ThreadUpdate> {
        self.thread.lock().unwrap_or_else(PoisonError::into_inner).next()
    }

    fn close_thread(&self) {
        *self.thread.lock().unwrap_or_else(PoisonError::into_inner) = OpenThread::default();
    }

    fn show_replies_in_rooms(&self, show: bool) {
        self.replies.store(show, std::sync::atomic::Ordering::Relaxed);
    }

    fn keep_thread(&self) -> bool {
        let open = std::mem::take(&mut *self.thread.lock().unwrap_or_else(PoisonError::into_inner));
        let keeps = open.open.is_some();
        if keeps {
            *self.kept_thread.lock().unwrap_or_else(PoisonError::into_inner) = open;
        }
        keeps
    }

    fn poll_kept_thread(&self) -> Option<ThreadUpdate> {
        self.kept_thread.lock().unwrap_or_else(PoisonError::into_inner).next()
    }

    fn let_go_of_thread(&self) {
        *self.kept_thread.lock().unwrap_or_else(PoisonError::into_inner) = OpenThread::default();
    }

    fn send_thread_text(
        &self,
        room_id: String,
        root: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Replying in the thread";
        let client = self.client.clone();
        let port = self.clone();
        Box::pin(async move {
            client
                .send_thread_message(&room_id, &root, &body)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            // The fake appends the echo and bumps the root's count; report both as diffs.
            let replies = client
                .open_thread(&room_id, &root)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            port.push_thread_reply(&room_id, &root, replies.last().cloned());
            port.push_root_change(&room_id, &root, &items);
            Ok(())
        })
    }
}

impl OpenThread {
    fn next(&mut self) -> Option<ThreadUpdate> {
        let diffs = self.diffs.pop_front()?;
        let (room_id, root) = self.open.clone()?;
        Some(ThreadUpdate {
            room_id,
            root,
            diffs,
        })
    }
}
