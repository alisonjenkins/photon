//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::ForumError;
use photon_client::RoomForum;
use photon_client::ThreadsError;
use photon_client::ThreadsPage;
use photon_client::room_forum;
use photon_client::set_forum;
use photon_client::threads;

use super::*;
use super::rooms::moderation_error;
use crate::client_port::ThreadsPort;

impl ThreadsPort for RealPort {
    fn send_message(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let OutgoingText {
                room_id,
                body,
                thread_root,
                in_reply_to,
                mentions,
                style,
            } = message;
            let sender = live_sender(inner.live().as_ref(), &room_id, thread_root.as_deref())?;
            let (operation, in_reply_to) = match (thread_root, in_reply_to) {
                (Some(_), _) => ("Replying in the thread", None),
                (None, Some(event_id)) => ("Replying to a message", Some(event_id)),
                (None, None) => ("Sending the message", None),
            };
            sender
                .send_styled(&body, &mentions, style, in_reply_to.as_deref())
                .await
                .map_err(|error| map_timeline(operation, &room_id, &error))
        })
    }

    fn open_thread(
        &self,
        room_id: String,
        root: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        let ticket = inner.thread_opens.begin();
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let handle = TimelineHandle::open_thread_by_id(
                &signed_in,
                &room_id,
                &root,
                &signed_in.session_id,
            )
            .await
            .map_err(|error| map_timeline("Opening the thread", &room_id, &error))?;
            let sender = handle.sender();
            if let Some(live) = inner.live().as_mut() {
                // As for a room: a thread opened or closed after this one was asked for wins.
                if !inner.thread_opens.is_latest(ticket) {
                    tracing::debug!(%room_id, %root, "thread opened after it was closed or replaced; dropped");
                    return Err(ClientPortError::Superseded);
                }
                live.thread = Some(OpenThread {
                    room_id,
                    root,
                    handle,
                    sender,
                });
            }
            Ok(())
        })
    }

    fn threads(
        &self,
        room_id: String,
        mine: bool,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ThreadsPage, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            threads(&signed_in, &room_id, mine, from)
                .await
                .map_err(|error| match error {
                    ThreadsError::UnknownRoom { .. } => ClientPortError::UnknownRoom { room_id },
                    ThreadsError::List(_) => ClientPortError::Failed {
                        operation: "Listing the threads",
                        source: cause(&error),
                    },
                })
        })
    }

    fn forum(
        &self,
        room_id: String,
        known: Option<RoomForum>,
    ) -> BoxFuture<'static, Result<RoomForum, ClientPortError>> {
        const OPERATION: &str = "Reading whether the room is a forum";
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            room_forum(&signed_in, &room_id, known)
                .await
                .map_err(|error| match error {
                    ForumError::Room(error) => moderation_error(&error, OPERATION, room_id),
                    ForumError::Threads(ThreadsError::UnknownRoom { .. }) => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    ForumError::Threads(ThreadsError::List(_)) | ForumError::Closed => {
                        ClientPortError::Failed {
                            operation: OPERATION,
                            source: cause(&error),
                        }
                    }
                })
        })
    }

    fn set_forum(
        &self,
        room_id: String,
        on: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_forum(&signed_in, &room_id, on)
                .await
                .map_err(|error| moderation_error(&error, "Making the room a forum", room_id))
        })
    }

    fn mark_thread_read(
        &self,
        room_id: String,
        root: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = {
                let live = inner.live();
                let live = live.as_ref().ok_or(ClientPortError::NotSignedIn)?;
                live.unread_threads.opened(&room_id, &root);
                [&live.thread, &live.kept_thread]
                    .into_iter()
                    .flatten()
                    .find(|open| open.room_id == room_id && open.root == root)
                    .map(|open| open.sender.clone())
            };
            let Some(sender) = sender else {
                // Closed since: it is read when it is opened again.
                return Ok(());
            };
            sender
                .mark_thread_read(private)
                .await
                .map(drop)
                .map_err(|error| map_timeline("Marking a thread read", &room_id, &error))
        })
    }

    fn poll_thread(&self) -> Option<ThreadUpdate> {
        let mut live = self.inner.live();
        live.as_mut()?.thread.as_mut()?.next()
    }

    fn close_thread(&self) {
        self.inner.thread_opens.cancel();
        if let Some(live) = self.inner.live().as_mut() {
            live.thread = None;
        }
    }

    fn keep_thread(&self) -> bool {
        self.inner.live().as_mut().is_some_and(|live| {
            let open = live.thread.take();
            let keeps = open.is_some();
            if keeps {
                live.kept_thread = open;
            }
            keeps
        })
    }

    fn poll_kept_thread(&self) -> Option<ThreadUpdate> {
        let mut live = self.inner.live();
        live.as_mut()?.kept_thread.as_mut()?.next()
    }

    fn let_go_of_thread(&self) {
        if let Some(live) = self.inner.live().as_mut() {
            live.kept_thread = None;
        }
    }

    fn send_thread_text(
        &self,
        room_id: String,
        root: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            // A thread timeline's sender is what puts the reply in the thread.
            let sender = live_sender(inner.live().as_ref(), &room_id, Some(&root))?;
            sender
                .send_text(&body)
                .await
                .map_err(|error| map_timeline("Replying in the thread", &room_id, &error))
        })
    }
}

impl OpenThread {
    /// The next batch of its diffs, or `None` when nothing is waiting.
    fn next(&mut self) -> Option<ThreadUpdate> {
        let diffs = self.handle.updates.try_next()?;
        Some(ThreadUpdate {
            room_id: self.room_id.clone(),
            root: self.root.clone(),
            diffs,
        })
    }
}
