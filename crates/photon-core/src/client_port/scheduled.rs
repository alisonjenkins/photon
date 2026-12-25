//! Messages to send later.

use photon_platform::BoxFuture;

use super::ClientPortError;
use super::OutgoingText;

/// Keeping messages to send later, and sending one without its room open.
/// Part of [`ClientPort`](super::ClientPort).
pub trait ScheduledPort {
    /// What [`Self::keep_scheduled`] last kept for the signed-in account.
    fn kept_scheduled(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading the messages to send later",
            })
        })
    }

    /// Keep `messages`, encrypted, until the account signs out; with `None`, keep nothing.
    fn keep_scheduled(
        &self,
        messages: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(messages);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Keeping the messages to send later",
            })
        })
    }

    /// Hand `message` to the send queue of its room, open or not. The queue sends it when
    /// there is a connection.
    fn send_to_room(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop(message);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Sending a message at its time",
            })
        })
    }
}

impl<T: ScheduledPort + ?Sized> ScheduledPort for std::sync::Arc<T> {
    fn kept_scheduled(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        (**self).kept_scheduled()
    }

    fn keep_scheduled(
        &self,
        messages: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).keep_scheduled(messages)
    }

    fn send_to_room(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).send_to_room(message)
    }
}
