//! The homeserver's own web page for the account.

use photon_client::ServerPageFor;
use photon_platform::BoxFuture;

use super::ClientPortError;

/// What a failed request was doing, for the words on screen.
pub(super) const OPERATION: &str = "Asking for your server's account page";

/// The homeserver's account page.
/// Part of [`ClientPort`](super::ClientPort).
pub trait ServerPagePort {
    /// The address of the homeserver's page for `what`; `None` when it has none.
    fn server_page(
        &self,
        what: ServerPageFor,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let _ = what;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: OPERATION,
            })
        })
    }
}

impl<T: ServerPagePort + ?Sized> ServerPagePort for std::sync::Arc<T> {
    fn server_page(
        &self,
        what: ServerPageFor,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        (**self).server_page(what)
    }
}
