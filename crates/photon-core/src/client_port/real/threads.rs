//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::ThreadsError;
use photon_client::ThreadsPage;
use photon_client::threads;

use super::*;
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
            } = message;
            let sender = live_sender(inner.live().as_ref(), &room_id, thread_root.as_deref())?;
            match (thread_root, in_reply_to) {
                (None, Some(event_id)) => sender
                    .send_reply_mentioning(&body, &mentions, &event_id)
                    .await
                    .map_err(|error| map_timeline("Replying to a message", &room_id, &error)),
                (Some(_), _) => sender
                    .send_mentioning(&body, &mentions)
                    .await
                    .map_err(|error| map_timeline("Replying in the thread", &room_id, &error)),
                (None, None) => sender
                    .send_mentioning(&body, &mentions)
                    .await
                    .map_err(|error| map_timeline("Sending the message", &room_id, &error)),
            }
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

    fn mark_thread_read(
        &self,
        room_id: String,
        root: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .thread
                .as_ref()
                .filter(|open| open.room_id == room_id && open.root == root)
                .map(|open| open.sender.clone());
            let Some(sender) = sender else {
                // Closed since: it is read when it is opened again.
                return Ok(());
            };
            sender
                .mark_thread_read()
                .await
                .map(drop)
                .map_err(|error| map_timeline("Marking a thread read", &room_id, &error))
        })
    }

    fn poll_thread(&self) -> Option<ThreadUpdate> {
        let mut live = self.inner.live();
        let open = live.as_mut()?.thread.as_mut()?;
        let diffs = open.handle.updates.try_next()?;
        let (room_id, root) = (open.room_id.clone(), open.root.clone());
        drop(live);
        Some(ThreadUpdate {
            room_id,
            root,
            diffs,
        })
    }

    fn close_thread(&self) {
        self.inner.thread_opens.cancel();
        if let Some(live) = self.inner.live().as_mut() {
            live.thread = None;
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
            let sender = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .thread
                .as_ref()
                .filter(|open| open.room_id == room_id && open.root == root)
                .map(|open| open.sender.clone());
            // A thread timeline's sender is what puts the reply in the thread.
            let sender = sender.ok_or(ClientPortError::Failed {
                operation: "Replying in the thread",
                source: Box::new(crate::client_port::Cause(
                    "that thread is not open".to_owned(),
                )),
            })?;
            sender
                .send_text(&body)
                .await
                .map_err(|error| map_timeline("Replying in the thread", &room_id, &error))
        })
    }
}
