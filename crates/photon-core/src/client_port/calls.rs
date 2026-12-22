//! What a call needs from the account. The call itself runs as the core's call task.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use super::*;
use photon_client::CallAlert;
use photon_client::CallIntent;
use photon_platform::BoxFuture;

/// What a call needs from the account.
/// Part of [`ClientPort`].
pub trait CallsPort {
    /// The signed-in account as a call needs it: homeserver, user id, device id and the HTTP
    /// adapter that sends as it.
    ///
    /// # Errors
    /// [`ClientPortError::NotSignedIn`] before sign-in; [`ClientPortError::Unsupported`] from a
    /// port with no homeserver behind it.
    fn call_account(&self) -> Result<CallAccount, ClientPortError> {
        Err(ClientPortError::Unsupported {
            operation: "Calling",
        })
    }

    /// The next thing someone else did to a call in one of this account's rooms: started it, or
    /// declined it. `None` when nothing waits. Never blocks.
    fn poll_call_alert(&self) -> Option<CallAlert> {
        None
    }

    /// Tell `room_id` that this account started the call it is now in: it rings in a chat
    /// between two people and notifies in a larger room. Nothing is sent before it is polled.
    fn announce_call(
        &self,
        _room_id: String,
        _intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Ringing the others",
            })
        })
    }

    /// Tell `room_id` that this account declines the call `notification_id` rang for.
    fn decline_call(
        &self,
        _room_id: String,
        _notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Declining a call",
            })
        })
    }
}

impl<T: CallsPort + ?Sized> CallsPort for std::sync::Arc<T> {
    fn call_account(&self) -> Result<CallAccount, ClientPortError> {
        (**self).call_account()
    }

    fn poll_call_alert(&self) -> Option<CallAlert> {
        (**self).poll_call_alert()
    }

    fn announce_call(
        &self,
        room_id: String,
        intent: CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).announce_call(room_id, intent)
    }

    fn decline_call(
        &self,
        room_id: String,
        notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).decline_call(room_id, notification_id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A port that is not signed in, unlike the trait's default "unsupported".
    struct NotSignedIn;

    impl CallsPort for NotSignedIn {
        fn call_account(&self) -> Result<CallAccount, ClientPortError> {
            Err(ClientPortError::NotSignedIn)
        }
    }

    #[test]
    fn a_shared_port_answers_as_the_port_it_shares() {
        let shared = Arc::new(NotSignedIn);
        assert!(matches!(
            CallsPort::call_account(&shared),
            Err(ClientPortError::NotSignedIn)
        ));
    }
}
