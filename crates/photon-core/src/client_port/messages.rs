//! The open room's timeline and what is sent to it.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::FetchWatch;
use photon_client::LinkedPage;
use photon_client::MessageVersion;
use photon_client::NewPoll;
use photon_client::KeyAsked;
use photon_client::MessageSource;
use photon_client::PlannedCall;
use photon_platform::BoxFuture;

use super::*;

/// The open room's timeline and what is sent to it.
/// Part of [`ClientPort`].
pub trait MessagesPort {
    /// The next batch of diffs for the open room's timeline, or `None` when nothing is
    /// waiting or no room is open. Never blocks.
    fn poll_timeline(&self) -> Option<TimelineUpdate>;

    /// Keep the open room's timeline as the one [`Self::poll_kept_room`] follows, in place of any
    /// kept before, whichever room opens next. No room is open afterwards. False when none was,
    /// or the port keeps none.
    fn keep_room(&self) -> bool {
        false
    }

    /// As [`Self::poll_timeline`], of the kept room.
    fn poll_kept_room(&self) -> Option<TimelineUpdate> {
        None
    }

    /// Who types in the kept room, once it changed.
    fn poll_kept_typing(&self) -> Option<TypingUpdate> {
        None
    }

    /// Load older history into the kept room; resolves `true` at the room's start.
    fn load_older_in_kept_room(&self) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Loading older messages",
            })
        })
    }

    /// Stop following the kept room, if any.
    fn let_go_of_room(&self) {}

    /// Send a plain-text message to the open room `room_id`. The message shows up in the
    /// timeline as a local echo; this resolves once it is queued, not once the server has it.
    fn send_text(
        &self,
        room_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>>;

    /// Send a plain-text reply to the event `in_reply_to` in the open room `room_id`. It
    /// shows up as a local echo like [`Self::send_text`]; this resolves once it is queued.
    fn send_reply(
        &self,
        room_id: String,
        in_reply_to: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, in_reply_to, body);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Replying to a message",
            })
        })
    }

    /// Read every version of the message `event_id` of the open room `room_id`, newest first.
    fn message_edits(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<Vec<MessageVersion>, ClientPortError>> {
        drop((room_id, event_id));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading a message's edits",
            })
        })
    }

    /// Read the JSON of the message `event_id` of the open room `room_id`.
    fn message_source(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<MessageSource, ClientPortError>> {
        drop((room_id, event_id));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading a message's source",
            })
        })
    }

    /// Ask again for the key of the message `event_id` in the room `room_id`, which will not
    /// decrypt.
    fn ask_for_key(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<KeyAsked, ClientPortError>> {
        drop((room_id, event_id));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Asking for a message's key",
            })
        })
    }

    /// Add this account's `key` reaction to the event `event_id` in the open room `room_id`,
    /// or take it back when it is already there. The change arrives through
    /// [`Self::poll_timeline`].
    fn toggle_reaction(
        &self,
        room_id: String,
        event_id: String,
        key: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id, key);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reacting to a message",
            })
        })
    }

    /// Replace the text of this account's message `event_id` in the open room `room_id`.
    /// The edited event arrives through [`Self::poll_timeline`].
    fn edit_message(
        &self,
        room_id: String,
        event_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id, body);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Editing a message",
            })
        })
    }

    /// Send `file` to the open room `room_id`, or to the thread at
    /// `thread_root`, which must be the open thread: a picture when the name says it is one,
    /// a file card otherwise. Its echo arrives through [`Self::poll_timeline`], or
    /// [`Self::poll_thread`] in a thread.
    fn send_file(
        &self,
        room_id: String,
        thread_root: Option<String>,
        file: OutgoingFile,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, thread_root, file));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Sending a file",
            })
        })
    }

    /// Send the message queued as `transaction_id` in the open room `room_id`, or in a thread of
    /// it, again after its send failed. Its new state arrives through [`Self::poll_timeline`],
    /// or [`Self::poll_thread`](super::ThreadsPort::poll_thread) in a thread.
    fn retry_send(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, transaction_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Sending a message again",
            })
        })
    }

    /// Drop the message queued as `transaction_id` in the open room `room_id`, or in a thread of
    /// it, so it is never sent. Its item goes the way [`Self::retry_send`]'s state comes.
    fn delete_unsent(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, transaction_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Deleting an unsent message",
            })
        })
    }

    /// Vote for `answers`, by id, in the poll `event_id` of the open room `room_id`, in place of
    /// any earlier vote. The change arrives through [`Self::poll_timeline`].
    fn vote_poll(
        &self,
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id, answers);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Voting in a poll",
            })
        })
    }

    /// End the poll `event_id` of the open room `room_id`.
    fn end_poll(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Ending a poll",
            })
        })
    }

    /// Start `poll` in the open room `room_id`.
    fn create_poll(
        &self,
        room_id: String,
        poll: NewPoll,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, poll);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Starting a poll",
            })
        })
    }

    /// Plan the call `plan` in the open room `room_id`; clients that do not know plans show
    /// `words`. Resolves once it is queued.
    fn plan_call(
        &self,
        room_id: String,
        plan: PlannedCall,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, plan, words));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Planning a call",
            })
        })
    }

    /// Send the message `event_id` of the open room `room_id` on to the room `to`. Resolves once
    /// it is queued there.
    fn forward_message(
        &self,
        room_id: String,
        event_id: String,
        to: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id, to);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Forwarding a message",
            })
        })
    }

    /// Report the message `event_id` of the open room `room_id` to the homeserver, for `reason`.
    fn report_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((room_id, event_id, reason));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reporting a message",
            })
        })
    }

    /// Delete the message `event_id` in the open room `room_id`, for `reason` if there is one,
    /// which the room can read. The deleted placeholder
    /// arrives through [`Self::poll_timeline`].
    fn delete_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (room_id, event_id, reason);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Deleting a message",
            })
        })
    }

    /// Ask the homeserver what `url`, a link in the room `room_id`, leads to. It is told of a
    /// link in an encrypted room only `even_encrypted`.
    fn link_preview(
        &self,
        room_id: String,
        url: String,
        even_encrypted: bool,
    ) -> BoxFuture<'static, Result<Option<LinkedPage>, ClientPortError>> {
        let _ = (room_id, url, even_encrypted);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Looking up a link",
            })
        })
    }

    /// The bytes of `media` at `size`, decrypted. The client caches them, so asking again is
    /// cheap.
    fn fetch_media(
        &self,
        media: Media,
        size: MediaSize,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        let _ = (media, size);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Fetching media",
            })
        })
    }

    /// [`Self::fetch_media`] for the whole file, telling `watch` how much of it has arrived.
    fn fetch_media_watched(
        &self,
        media: Media,
        watch: FetchWatch,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        let _ = (media, watch);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Fetching media",
            })
        })
    }
}

impl<T: MessagesPort + ?Sized> MessagesPort for std::sync::Arc<T> {
    fn poll_timeline(&self) -> Option<TimelineUpdate> {
        (**self).poll_timeline()
    }

    fn keep_room(&self) -> bool {
        (**self).keep_room()
    }

    fn poll_kept_room(&self) -> Option<TimelineUpdate> {
        (**self).poll_kept_room()
    }

    fn poll_kept_typing(&self) -> Option<TypingUpdate> {
        (**self).poll_kept_typing()
    }

    fn load_older_in_kept_room(&self) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        (**self).load_older_in_kept_room()
    }

    fn let_go_of_room(&self) {
        (**self).let_go_of_room();
    }

    fn send_text(
        &self,
        room_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_text(room_id, body)
    }

    fn send_reply(
        &self,
        room_id: String,
        in_reply_to: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_reply(room_id, in_reply_to, body)
    }

    fn message_edits(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<Vec<MessageVersion>, ClientPortError>> {
        (**self).message_edits(room_id, event_id)
    }

    fn message_source(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<MessageSource, ClientPortError>> {
        (**self).message_source(room_id, event_id)
    }

    fn ask_for_key(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<KeyAsked, ClientPortError>> {
        (**self).ask_for_key(room_id, event_id)
    }

    fn toggle_reaction(
        &self,
        room_id: String,
        event_id: String,
        key: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).toggle_reaction(room_id, event_id, key)
    }

    fn edit_message(
        &self,
        room_id: String,
        event_id: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).edit_message(room_id, event_id, body)
    }

    fn send_file(
        &self,
        room_id: String,
        thread_root: Option<String>,
        file: OutgoingFile,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_file(room_id, thread_root, file)
    }

    fn retry_send(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).retry_send(room_id, transaction_id)
    }

    fn delete_unsent(
        &self,
        room_id: String,
        transaction_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).delete_unsent(room_id, transaction_id)
    }

    fn vote_poll(
        &self,
        room_id: String,
        event_id: String,
        answers: Vec<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).vote_poll(room_id, event_id, answers)
    }

    fn end_poll(
        &self,
        room_id: String,
        event_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).end_poll(room_id, event_id)
    }

    fn plan_call(
        &self,
        room_id: String,
        plan: PlannedCall,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).plan_call(room_id, plan, words)
    }

    fn create_poll(
        &self,
        room_id: String,
        poll: NewPoll,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).create_poll(room_id, poll)
    }

    fn forward_message(
        &self,
        room_id: String,
        event_id: String,
        to: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).forward_message(room_id, event_id, to)
    }

    fn report_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).report_message(room_id, event_id, reason)
    }

    fn delete_message(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).delete_message(room_id, event_id, reason)
    }

    fn link_preview(
        &self,
        room_id: String,
        url: String,
        even_encrypted: bool,
    ) -> BoxFuture<'static, Result<Option<LinkedPage>, ClientPortError>> {
        (**self).link_preview(room_id, url, even_encrypted)
    }

    fn fetch_media(
        &self,
        media: Media,
        size: MediaSize,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        (**self).fetch_media(media, size)
    }

    fn fetch_media_watched(
        &self,
        media: Media,
        watch: FetchWatch,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        (**self).fetch_media_watched(media, watch)
    }
}
