//! What a call needs from the account.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::CallsPort;

impl CallsPort for RealPort {
    fn call_account(&self) -> Result<photon_client::CallAccount, ClientPortError> {
        let (client, call_keys) = self
            .inner
            .live()
            .as_ref()
            .map(|live| (live.signed_in.client.clone(), live.call_keys.clone()))
            .ok_or(ClientPortError::NotSignedIn)?;
        photon_client::CallAccount::from_client(&client, call_keys)
            .map_err(|_| ClientPortError::NotSignedIn)
    }

    fn poll_call_alert(&self) -> Option<photon_client::CallAlert> {
        self.inner.live().as_mut()?.call_alerts.try_next()
    }

    fn announce_call(
        &self,
        room_id: String,
        intent: photon_client::CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::announce_call(&signed_in, &room_id, intent)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Ringing the others",
                    source: cause(&error),
                })
        })
    }

    fn decline_call(
        &self,
        room_id: String,
        notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::decline_call(&signed_in, &room_id, &notification_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Declining a call",
                    source: cause(&error),
                })
        })
    }
}
