//! The homeserver's account page in the fake.

use super::FakeClient;
use super::FakeError;
use super::Operation;
use crate::ServerPageFor;

impl FakeClient {
    /// Give the homeserver an account page at `address`.
    #[must_use]
    pub fn with_server_page(self, address: &str) -> Self {
        self.state().server_page = Some(address.to_owned());
        self
    }

    /// The homeserver's page for `what`, the action added to the address given.
    ///
    /// # Errors
    /// The scripted failure, or [`FakeError::SignedOut`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn server_page(&self, what: ServerPageFor) -> Result<Option<String>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::ServerPage)?;
        Self::signed_in(&state, Operation::ServerPage)?;
        let action = match what {
            ServerPageFor::Details => "org.matrix.profile",
            ServerPageFor::CloseAccount => "org.matrix.account_deactivate",
        };
        Ok(state
            .server_page
            .as_ref()
            .map(|page| format!("{page}?action={action}")))
    }
}
