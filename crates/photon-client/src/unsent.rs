//! This account's messages that could not be sent: why, and sending them again or dropping them.
//!
//! The SDK keeps an unsent message, files included, in its store, so all of this also works on
//! what an earlier run of the app left behind.

use matrix_sdk::Room;
use matrix_sdk::send_queue::{LocalEchoContent, SendHandle};
use matrix_sdk::{Error, QueueWedgeError};

use crate::TimelineError;

/// Why a message was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendFailure {
    /// The homeserver did not answer, or was too busy to. The message is tried again by itself.
    Unreachable,
    /// The homeserver no longer takes this sign-in.
    SignInExpired,
    /// The homeserver does not let this account send it here.
    Refused,
    /// The message or file is larger than the homeserver takes.
    TooLarge,
    /// Someone in the room has a device they have not verified, and the settings keep messages
    /// from those.
    UnverifiedDevices,
    /// Someone this account had verified has a new identity.
    IdentityChanged,
    /// This device must be verified before it can send here.
    VerifyThisDevice,
    /// The file to send is no longer in the store.
    FileMissing,
    /// Anything else. The log has the error.
    Other,
}

/// Why the send that failed with `error` did. After a restart the SDK hands over the summary it
/// stored in place of the first error; both come out the same.
pub fn send_failure(error: &Error, is_recoverable: bool) -> SendFailure {
    if is_recoverable {
        return SendFailure::Unreachable;
    }
    match QueueWedgeError::from(error) {
        QueueWedgeError::InsecureDevices { .. } => SendFailure::UnverifiedDevices,
        QueueWedgeError::IdentityViolations { .. } => SendFailure::IdentityChanged,
        QueueWedgeError::CrossVerificationRequired => SendFailure::VerifyThisDevice,
        QueueWedgeError::ExpiredAccessToken => SendFailure::SignInExpired,
        QueueWedgeError::MissingMediaContent => SendFailure::FileMissing,
        QueueWedgeError::InvalidMimeType { .. } => SendFailure::Other,
        QueueWedgeError::GenericApiError { msg } => refused_by_server(&msg),
    }
}

/// What the homeserver's error code says. The stored summary keeps the code only in its text,
/// as `[413 / M_TOO_LARGE] …`.
fn refused_by_server(error: &str) -> SendFailure {
    let code = |status: &str, code: &str| {
        error.contains(&format!("[{status}")) || error.contains(&format!("/ {code}]"))
    };
    if code("413", "M_TOO_LARGE") {
        SendFailure::TooLarge
    } else if code("403", "M_FORBIDDEN") {
        SendFailure::Refused
    } else {
        SendFailure::Other
    }
}

/// The handle of the message queued in `room` as `transaction_id`, from the room's queue rather
/// than an open timeline: a thread's message is in the same queue.
async fn queued(room: &Room, transaction_id: &str) -> Result<SendHandle, TimelineError> {
    let (echoes, _updates) =
        room.send_queue()
            .subscribe()
            .await
            .map_err(|source| TimelineError::ReadQueue {
                room_id: room.room_id().to_string(),
                source,
            })?;
    echoes
        .into_iter()
        .find(|echo| echo.transaction_id == transaction_id)
        .and_then(|echo| match echo.content {
            LocalEchoContent::Event { send_handle, .. } => Some(send_handle),
            _ => None,
        })
        .ok_or_else(|| not_queued(room, transaction_id))
}

fn not_queued(room: &Room, transaction_id: &str) -> TimelineError {
    TimelineError::NotQueued {
        room_id: room.room_id().to_string(),
        transaction_id: transaction_id.to_owned(),
    }
}

/// Send the message queued in `room` as `transaction_id` again.
pub async fn retry(room: &Room, transaction_id: &str) -> Result<(), TimelineError> {
    queued(room, transaction_id)
        .await?
        .unwedge()
        .await
        .map_err(|source| TimelineError::Retry {
            room_id: room.room_id().to_string(),
            transaction_id: transaction_id.to_owned(),
            source,
        })?;
    // After a passing failure the SDK stopped the whole room's queue, not just this message.
    room.send_queue().set_enabled(true);
    tracing::debug!("an unsent message is tried again");
    Ok(())
}

/// Take the message queued in `room` as `transaction_id` out of the queue.
pub async fn delete(room: &Room, transaction_id: &str) -> Result<(), TimelineError> {
    let dropped = queued(room, transaction_id)
        .await?
        .abort()
        .await
        .map_err(|source| TimelineError::Discard {
            room_id: room.room_id().to_string(),
            transaction_id: transaction_id.to_owned(),
            source,
        })?;
    if !dropped {
        return Err(not_queued(room, transaction_id));
    }
    tracing::debug!("an unsent message was deleted");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(msg: &str) -> SendFailure {
        send_failure(
            &QueueWedgeError::GenericApiError {
                msg: msg.to_owned(),
            }
            .into(),
            false,
        )
    }

    #[test]
    fn a_stored_failure_keeps_its_reason() {
        assert_eq!(
            stored("the server returned an error: [413 / M_TOO_LARGE] event too large"),
            SendFailure::TooLarge
        );
        assert_eq!(stored("[413] <non-json bytes>"), SendFailure::TooLarge);
        assert_eq!(
            stored("[403 / M_FORBIDDEN] you may not post here"),
            SendFailure::Refused
        );
        assert_eq!(stored("[400 / M_BAD_JSON] 413 and 403"), SendFailure::Other);
        assert_eq!(
            send_failure(&QueueWedgeError::MissingMediaContent.into(), false),
            SendFailure::FileMissing
        );
        assert_eq!(
            send_failure(&QueueWedgeError::ExpiredAccessToken.into(), false),
            SendFailure::SignInExpired
        );
    }

    #[test]
    fn a_passing_failure_is_the_homeserver_out_of_reach() {
        let error = Error::UnknownError("boom".into());
        assert_eq!(send_failure(&error, true), SendFailure::Unreachable);
        assert_eq!(send_failure(&error, false), SendFailure::Other);
    }
}
