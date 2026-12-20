//! What a call needs from the account. The call itself runs as the core's call task.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use super::*;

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
}

impl<T: CallsPort + ?Sized> CallsPort for std::sync::Arc<T> {
    fn call_account(&self) -> Result<CallAccount, ClientPortError> {
        (**self).call_account()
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
