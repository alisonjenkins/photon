//! The open room's timeline and what is sent to it.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::FetchWatch;
use photon_client::LinkedPage;
use photon_client::KeyAsked;
use photon_client::MessageVersion;
use photon_client::MessageSource;

use super::*;
use crate::client_port::MessagesPort;
use photon_client::NewPoll;
use crate::client_port::OutgoingFile;

impl MessagesPort for FakePort {
    fn poll_timeline(&self) -> Option<TimelineUpdate> {
        let mut open = self.timeline.lock().unwrap_or_else(PoisonError::into_inner);
        let diffs = open.diffs.pop_front()?;
        let (room_id, around) = (open.room_id.clone()?, open.around.clone());
        let unread_from = open.unread_from.take();
        drop(open);
        Some(TimelineUpdate {
            room_id,
            around,
            unread_from,
            diffs,
        })
    }

    fn send_text(
        &self,
        room_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .send_message(&room_id, &body)
                .await
                .map_err(|error| map_error("Sending the message", error))?;
            // The fake appends the echo to its own list; report it as the next diff.
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error("Sending the message", error))?;
            push_own_echo(&timeline, &room_id, items.last().cloned());
            Ok(())
        })
    }

    fn send_reply(
        &self,
        room_id: String,
        in_reply_to: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Replying to a message";
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .send_reply(&room_id, &in_reply_to, &body)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_own_echo(&timeline, &room_id, items.last().cloned());
            Ok(())
        })
    }

    fn message_edits(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<Vec<MessageVersion>, ClientPortError>> {
        self.log_request("message_edits");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .message_edits(&room_id, &event_id)
                .await
                .map_err(|error| map_error("Reading a message's edits", error))
        })
    }

    fn message_source(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<MessageSource, ClientPortError>> {
        self.log_request("message_source");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .message_source(&room_id, &event_id)
                .await
                .map_err(|error| map_error("Reading a message's source", error))
        })
    }

    fn ask_for_key(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<KeyAsked, ClientPortError>> {
        self.log_request("ask_for_key");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .ask_for_key(&room_id, &event_id)
                .await
                .map_err(|error| map_error("Asking for a message's key", error))
        })
    }

    fn toggle_reaction(
        &self,
        room_id: String,
        event_id: String,
        key: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Reacting to a message";
        self.log_request("toggle_reaction");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .toggle_reaction(&room_id, &event_id, &key)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_changed_event(&timeline, &room_id, items, &event_id);
            Ok(())
        })
    }

    fn edit_message(
        &self,
        room_id: String,
        event_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Editing a message";
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .edit(&room_id, &event_id, &body)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_changed_event(&timeline, &room_id, items, &event_id);
            Ok(())
        })
    }

    fn send_file(
        &self,
        room_id: String,
        thread_root: Option<String>,
        file: OutgoingFile,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Sending a file";
        let OutgoingFile {
            filename,
            bytes,
            caption,
            in_reply_to,
            voice,
            details,
        } = file;
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        let port = self.clone();
        Box::pin(async move {
            let caption = caption.as_deref();
            if let Some(root) = thread_root {
                let sent = if let Some(note) = voice {
                    client.send_voice(&room_id, Some(&root), &filename, &bytes, note, None)
                } else {
                    client
                        .send_thread_file(&room_id, &root, &filename, &bytes, details, caption)
                        .await
                };
                sent.map_err(|error| map_error(OPERATION, error))?;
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
                return Ok(());
            }
            let in_reply_to = in_reply_to.as_deref();
            let sent = if let Some(note) = voice {
                client.send_voice(&room_id, None, &filename, &bytes, note, in_reply_to)
            } else {
                client
                    .send_file(&room_id, &filename, &bytes, details, caption, in_reply_to)
                    .await
            };
            sent.map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_own_echo(&timeline, &room_id, items.last().cloned());
            Ok(())
        })
    }

    fn retry_send(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Sending a message again";
        self.log_request("retry_send");
        let port = self.clone();
        Box::pin(async move {
            port.client
                .retry_send(&room_id, &transaction_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            port.report_again(&room_id, OPERATION).await
        })
    }

    fn delete_unsent(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Deleting an unsent message";
        self.log_request("delete_unsent");
        let port = self.clone();
        Box::pin(async move {
            port.client
                .delete_unsent(&room_id, &transaction_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            port.report_again(&room_id, OPERATION).await
        })
    }

    fn vote_poll(
        &self,
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Voting in a poll";
        self.log_request("vote_poll");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .vote(&room_id, &event_id, &answers)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_changed_event(&timeline, &room_id, items, &event_id);
            Ok(())
        })
    }

    fn end_poll(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Ending a poll";
        self.log_request("end_poll");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .end_poll(&room_id, &event_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_changed_event(&timeline, &room_id, items, &event_id);
            Ok(())
        })
    }

    fn create_poll(
        &self,
        room_id: String,
        poll: NewPoll,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Starting a poll";
        self.log_request("create_poll");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .create_poll(&room_id, &poll)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_own_echo(&timeline, &room_id, items.last().cloned());
            Ok(())
        })
    }

    fn plan_call(
        &self,
        room_id: String,
        plan: photon_client::PlannedCall,
        _words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Planning a call";
        self.log_request("plan_call");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .plan_call(&room_id, &plan)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_own_echo(&timeline, &room_id, items.last().cloned());
            Ok(())
        })
    }

    fn forward_message(
        &self,
        room_id: String,
        event_id: String,
        to: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Forwarding a message";
        self.log_request("forward_message");
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .forward(&room_id, &event_id, &to)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&to)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_own_echo(&timeline, &to, items.last().cloned());
            Ok(())
        })
    }

    fn report_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("report_message");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .report(&room_id, &event_id, reason.as_deref())
                .await
                .map_err(|error| map_error("Reporting a message", error))
        })
    }

    fn delete_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        const OPERATION: &str = "Deleting a message";
        let client = self.client.clone();
        let timeline = Arc::clone(&self.timeline);
        Box::pin(async move {
            client
                .redact(&room_id, &event_id, reason.as_deref())
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            let items = client
                .open_timeline(&room_id)
                .await
                .map_err(|error| map_error(OPERATION, error))?;
            push_changed_event(&timeline, &room_id, items, &event_id);
            Ok(())
        })
    }

    fn link_preview(
        &self,
        room_id: String,
        url: String,
        even_encrypted: bool,
    ) -> BoxFuture<'static, Result<Option<LinkedPage>, ClientPortError>> {
        self.log_request("link_preview");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .link_preview(&room_id, &url, even_encrypted)
                .await
                .map_err(|error| map_error("Looking up a link", error))
        })
    }

    fn fetch_media(
        &self,
        media: Media,
        size: MediaSize,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        self.log_request("fetch_media");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .fetch_media(&media, size)
                .await
                .map_err(|error| map_error("Fetching media", error))
        })
    }

    fn fetch_media_watched(
        &self,
        media: Media,
        watch: FetchWatch,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .fetch_media_watched(&media, watch)
                .await
                .map_err(|error| map_error("Fetching media", error))
        })
    }
}
