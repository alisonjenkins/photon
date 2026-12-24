//! Finding the homeserver, in memory.

use super::{FakeClient, FakeError, Operation};
use crate::FoundServer;

/// A homeserver with every way to sign in.
pub(super) fn everything() -> FoundServer {
    FoundServer {
        homeserver: "https://matrix.example.org/".to_owned(),
        password: true,
        sso: true,
        sign_up: true,
        phone: true,
    }
}

impl FakeClient {
    /// Have every server's name lead to `server`.
    #[must_use]
    pub fn with_server(self, server: FoundServer) -> Self {
        self.state().server = server;
        self
    }

    /// Have somebody signed in to the homeserver at `address` before.
    #[must_use]
    pub fn with_last_homeserver(self, address: &str) -> Self {
        self.state().last_homeserver = Some(address.to_owned());
        self
    }

    /// The homeserver somebody last signed in to.
    #[must_use]
    pub fn last_homeserver(&self) -> Option<String> {
        self.state().last_homeserver.clone()
    }

    /// Find the homeserver of `server`.
    ///
    /// # Errors
    /// A failure scripted for [`Operation::FindServer`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn find_server(&self, server: &str) -> Result<FoundServer, FakeError> {
        let _ = server;
        let mut state = self.state();
        Self::check(&mut state, Operation::FindServer)?;
        Ok(state.server.clone())
    }
}
