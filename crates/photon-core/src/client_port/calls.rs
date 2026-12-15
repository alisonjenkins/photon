//! What a call needs from the account, and what the core asks of the call itself.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use super::*;

/// Why the port could not start a call. One variant per cause the core tells a GUI apart;
/// the detail the server gave goes to the log at the failure site, never into this value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallPortError {
    #[error("the call membership was not sent to the room")]
    MembershipNotSent,
    #[error("the call service refused the media token")]
    TokenRefused,
    #[error("the media server could not be reached")]
    MediaServerUnreachable,
    #[error("this port cannot make calls")]
    Unsupported,
}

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

    /// Send the membership, get the media token and connect to the media server, for the
    /// call in `room_id`. Resolves once media can flow.
    fn join_call(
        &self,
        _room_id: &str,
    ) -> elementium_platform::BoxFuture<'static, Result<(), CallPortError>> {
        Box::pin(async { Err(CallPortError::Unsupported) })
    }

    /// Remove the membership and release the media of the running call.
    fn leave_call(&self) -> elementium_platform::BoxFuture<'static, ()> {
        Box::pin(async {})
    }

    fn set_call_microphone_muted(&self, _muted: bool) {}

    fn set_call_camera_on(&self, _on: bool) {}

    /// Play `user_id`'s devices at `percent` of their level; 100 is as sent.
    fn set_call_participant_volume(&self, _user_id: &str, _percent: u8) {}
}
