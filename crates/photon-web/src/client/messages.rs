//! The open room's timeline and what is sent to it.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::LinkedPage;

use super::*;
use photon_client::NewPoll;
use photon_client::PlannedCall;
use photon_client::FetchWatch;
use photon_client::KeyAsked;
use photon_core::client_port::MessagesPort;
use photon_core::client_port::OutgoingFile;

/// The browser build keeps no index of messages yet.
impl photon_core::client_port::SearchPort for WebClientPort {}

impl MessagesPort for WebClientPort {
    fn poll_timeline(&self) -> Option<TimelineUpdate> {
        self.next(|inbox| &inbox.timeline)
    }

    fn send_text(
        &self,
        room_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending the message", move |port| {
            port.send_text(room_id, body)
        })
    }

    fn send_reply(
        &self,
        room_id: String,
        in_reply_to: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Replying to a message", move |port| {
            port.send_reply(room_id, in_reply_to, body)
        })
    }

    fn message_edits(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<Vec<photon_client::MessageVersion>, ClientPortError>> {
        self.forward("Reading a message's edits", move |port| {
            port.message_edits(room_id, event_id)
        })
    }

    fn message_source(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<photon_client::MessageSource, ClientPortError>> {
        self.forward("Reading a message's source", move |port| {
            port.message_source(room_id, event_id)
        })
    }

    fn ask_for_key(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<KeyAsked, ClientPortError>> {
        self.forward("Asking for a message's key", move |port| {
            port.ask_for_key(room_id, event_id)
        })
    }

    fn toggle_reaction(
        &self,
        room_id: String,
        event_id: String,
        key: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Reacting to a message", move |port| {
            port.toggle_reaction(room_id, event_id, key)
        })
    }

    fn edit_message(
        &self,
        room_id: String,
        event_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Editing a message", move |port| {
            port.edit_message(room_id, event_id, body)
        })
    }

    fn send_file(
        &self,
        room_id: String,
        thread_root: Option<String>,
        file: OutgoingFile,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending a file", move |port| {
            port.send_file(room_id, thread_root, file)
        })
    }

    fn retry_send(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending a message again", move |port| {
            port.retry_send(room_id, transaction_id)
        })
    }

    fn delete_unsent(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Deleting an unsent message", move |port| {
            port.delete_unsent(room_id, transaction_id)
        })
    }

    fn forward_message(
        &self,
        room_id: String,
        event_id: String,
        to: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Forwarding a message", move |port| {
            port.forward_message(room_id, event_id, to)
        })
    }

    fn report_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Reporting a message", move |port| {
            port.report_message(room_id, event_id, reason)
        })
    }

    fn delete_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Deleting a message", move |port| {
            port.delete_message(room_id, event_id, reason)
        })
    }

    fn link_preview(
        &self,
        room_id: String,
        url: String,
        even_encrypted: bool,
    ) -> BoxFuture<'static, Result<Option<LinkedPage>, ClientPortError>> {
        self.forward("Looking up a link", move |port| {
            port.link_preview(room_id, url, even_encrypted)
        })
    }

    fn fetch_media(
        &self,
        media: Media,
        size: MediaSize,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        self.forward("Fetching media", move |port| port.fetch_media(media, size))
    }

    fn fetch_media_watched(
        &self,
        media: Media,
        watch: FetchWatch,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        self.forward("Fetching media", move |port| {
            port.fetch_media_watched(media, watch)
        })
    }

    fn keep_room(&self) -> bool {
        self.here().is_some_and(|port| port.keep_room())
    }

    fn poll_kept_room(&self) -> Option<TimelineUpdate> {
        self.here()?.poll_kept_room()
    }

    fn poll_kept_typing(&self) -> Option<TypingUpdate> {
        self.here()?.poll_kept_typing()
    }

    fn load_older_in_kept_room(&self) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.on_page("Loading older messages", |port| port.load_older_in_kept_room())
    }

    fn let_go_of_room(&self) {
        if let Some(port) = self.here() {
            port.let_go_of_room();
        }
    }

    fn vote_poll(
        &self,
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Voting in a poll", |port| port.vote_poll(room_id, event_id, answers))
    }

    fn end_poll(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Ending a poll", |port| port.end_poll(room_id, event_id))
    }

    fn create_poll(
        &self,
        room_id: String,
        poll: NewPoll,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Starting a poll", |port| port.create_poll(room_id, poll))
    }

    fn plan_call(
        &self,
        room_id: String,
        plan: PlannedCall,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.on_page("Planning a call", |port| port.plan_call(room_id, plan, words))
    }
}
