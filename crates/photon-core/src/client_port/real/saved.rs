//! Messages saved for later, kept in the account data.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::SavedError;
use photon_client::SavedMessage;
use photon_client::SavedRef;
use photon_client::saved_messages;
use photon_client::saved_refs;
use photon_client::set_saved;

use super::*;
use crate::client_port::SavedPort;

impl SavedPort for RealPort {
    fn saved_refs(&self) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            saved_refs(&signed_in)
                .await
                .map_err(|error| failed("Reading the saved messages", &error))
        })
    }

    fn saved_messages(&self) -> BoxFuture<'static, Result<Vec<SavedMessage>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            saved_messages(&signed_in)
                .await
                .map_err(|error| failed("Reading the saved messages", &error))
        })
    }

    fn set_saved(
        &self,
        id: SavedRef,
        saved: bool,
    ) -> BoxFuture<'static, Result<Vec<SavedRef>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_saved(&signed_in, &id, saved)
                .await
                .map_err(|error| failed("Saving a message", &error))
        })
    }
}

fn failed(operation: &'static str, error: &SavedError) -> ClientPortError {
    ClientPortError::Failed {
        operation,
        source: cause(error),
    }
}
