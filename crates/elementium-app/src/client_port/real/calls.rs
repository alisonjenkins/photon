//! What a call needs from the account.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::CallsPort;

impl CallsPort for RealPort {
    fn call_account(&self) -> Result<elementium_client::CallAccount, ClientPortError> {
        let (client, call_keys) = self
            .inner
            .live()
            .as_ref()
            .map(|live| (live.signed_in.client.clone(), live.call_keys.clone()))
            .ok_or(ClientPortError::NotSignedIn)?;
        elementium_client::CallAccount::from_client(&client, call_keys)
            .map_err(|_| ClientPortError::NotSignedIn)
    }
}
