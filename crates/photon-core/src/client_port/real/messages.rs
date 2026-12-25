//! The open room's timeline and what is sent to it.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::LinkPreviewError;
use photon_client::LinkedPage;
use photon_client::link_preview;

use photon_client::KeyAsked;
use photon_client::MessageVersion;
use photon_client::MessageSource;

use super::*;
use photon_client::FetchWatch;

use crate::client_port::MessagesPort;
use photon_client::NewPoll;
use crate::client_port::OutgoingFile;

impl MessagesPort for RealPort {
    fn poll_timeline(&self) -> Option<TimelineUpdate> {
        self.inner.live().as_mut()?.timeline.as_mut()?.next()
    }

    fn keep_room(&self) -> bool {
        self.inner.live().as_mut().is_some_and(|live| {
            let open = live.timeline.take();
            let keeps = open.is_some();
            if keeps {
                live.kept_room = open;
                live.thread = None;
            }
            keeps
        })
    }

    fn poll_kept_room(&self) -> Option<TimelineUpdate> {
        self.inner.live().as_mut()?.kept_room.as_mut()?.next()
    }

    fn poll_kept_typing(&self) -> Option<TypingUpdate> {
        self.inner.live().as_mut()?.kept_room.as_mut()?.typing()
    }

    fn load_older_in_kept_room(&self) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        let live = self.inner.live();
        let kept = live.as_ref().and_then(|live| live.kept_room.as_ref());
        let kept = kept.map(|open| (open.room_id.clone(), open.handle.pager()));
        drop(live);
        Box::pin(async move {
            let (room_id, pager) = kept.ok_or(ClientPortError::NotSignedIn)?;
            pager
                .paginate_back(HISTORY_PAGE)
                .await
                .map_err(|error| map_timeline("Loading older messages", &room_id, &error))
        })
    }

    fn let_go_of_room(&self) {
        if let Some(live) = self.inner.live().as_mut() {
            live.kept_room = None;
        }
    }

    fn send_text(
        &self,
        room_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = room_sender(inner.live().as_ref(), &room_id)?;
            sender
                .send_text(&body)
                .await
                .map_err(|error| map_timeline("Sending the message", &room_id, &error))
        })
    }

    fn send_reply(
        &self,
        room_id: String,
        in_reply_to: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = room_sender(inner.live().as_ref(), &room_id)?;
            sender
                .send_reply(&body, &in_reply_to)
                .await
                .map_err(|error| map_timeline("Replying to a message", &room_id, &error))
        })
    }

    fn message_edits(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<Vec<MessageVersion>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .edits(&event_id)
                .await
                .map_err(|error| map_timeline("Reading a message's edits", &room_id, &error))
        })
    }

    fn message_source(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<MessageSource, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .source(&event_id)
                .await
                .map_err(|error| map_timeline("Reading a message's source", &room_id, &error))
        })
    }

    fn ask_for_key(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<KeyAsked, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::ask_for_key(&signed_in, &room_id, &event_id)
                .await
                .map_err(|error| map_timeline("Asking for a message's key", &room_id, &error))
        })
    }

    fn toggle_reaction(
        &self,
        room_id: String,
        event_id: String,
        key: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .toggle_reaction(&event_id, &key)
                .await
                .map_err(|error| map_timeline("Reacting to a message", &room_id, &error))
        })
    }

    fn edit_message(
        &self,
        room_id: String,
        event_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .edit(&event_id, &body)
                .await
                .map_err(|error| map_timeline("Editing a message", &room_id, &error))
        })
    }

    fn send_file(
        &self,
        room_id: String,
        thread_root: Option<String>,
        file: OutgoingFile,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            // The thread's own timeline marks what it sends as in the thread.
            let sender = live_sender(inner.live().as_ref(), &room_id, thread_root.as_deref())?;
            // In a thread its root says what a file belongs to.
            let in_reply_to = file.in_reply_to.as_deref().filter(|_| thread_root.is_none());
            let sent = if let Some(note) = file.voice {
                sender
                    .send_voice(&file.filename, file.bytes, note, in_reply_to)
                    .await
            } else {
                let caption = file.caption.as_deref();
                sender
                    .send_file(&file.filename, file.bytes, file.details, caption, in_reply_to)
                    .await
            };
            sent
                .map_err(|error| map_timeline("Sending a file", &room_id, &error))
        })
    }

    fn retry_send(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            // Any of them reaches the room's queue.
            let sender = any_sender(inner.live().as_ref(), &room_id)?;
            sender
                .retry_send(&transaction_id)
                .await
                .map_err(|error| map_timeline("Sending a message again", &room_id, &error))
        })
    }

    fn delete_unsent(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            // Any of them reaches the room's queue.
            let sender = any_sender(inner.live().as_ref(), &room_id)?;
            sender
                .delete_unsent(&transaction_id)
                .await
                .map_err(|error| map_timeline("Deleting an unsent message", &room_id, &error))
        })
    }

    fn vote_poll(
        &self,
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .vote(&event_id, answers)
                .await
                .map_err(|error| map_timeline("Voting in a poll", &room_id, &error))
        })
    }

    fn end_poll(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .end_poll(&event_id)
                .await
                .map_err(|error| map_timeline("Ending a poll", &room_id, &error))
        })
    }

    fn create_poll(
        &self,
        room_id: String,
        poll: NewPoll,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = live_sender(inner.live().as_ref(), &room_id, None)?;
            sender
                .create_poll(&poll)
                .await
                .map_err(|error| map_timeline("Starting a poll", &room_id, &error))
        })
    }

    fn plan_call(
        &self,
        room_id: String,
        plan: photon_client::PlannedCall,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let sender = live_sender(inner.live().as_ref(), &room_id, None)?;
            sender
                .plan_call(&plan, &words)
                .await
                .map_err(|error| map_timeline("Planning a call", &room_id, &error))
        })
    }

    fn forward_message(
        &self,
        room_id: String,
        event_id: String,
        to: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .forward(&event_id, &to)
                .await
                .map_err(|error| map_timeline("Forwarding a message", &to, &error))
        })
    }

    fn report_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .report(&event_id, reason)
                .await
                .map_err(|error| map_timeline("Reporting a message", &room_id, &error))
        })
    }

    fn delete_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let senders = senders_in(inner.live().as_ref(), &room_id)?;
            let sender = sender_with(senders, &event_id).await?;
            sender
                .redact(&event_id, reason.as_deref())
                .await
                .map_err(|error| map_timeline("Deleting a message", &room_id, &error))
        })
    }

    fn link_preview(
        &self,
        room_id: String,
        url: String,
        even_encrypted: bool,
    ) -> BoxFuture<'static, Result<Option<LinkedPage>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            link_preview(&signed_in, &room_id, &url, even_encrypted)
                .await
                .map_err(|error| match error {
                    LinkPreviewError::UnknownRoom { room_id } => {
                        ClientPortError::UnknownRoom { room_id }
                    }
                    LinkPreviewError::Private { .. } | LinkPreviewError::Fetch => {
                        ClientPortError::Failed {
                            operation: "Looking up a link",
                            source: cause(&error),
                        }
                    }
                })
        })
    }

    fn fetch_media(
        &self,
        media: Media,
        size: MediaSize,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            fetch_media(&signed_in, &media, size)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Fetching media",
                    source: cause(&error),
                })
        })
    }

    fn fetch_media_watched(
        &self,
        media: Media,
        watch: FetchWatch,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            fetch_media_watched(&signed_in, &media, watch)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Fetching media",
                    source: cause(&error),
                })
        })
    }
}
