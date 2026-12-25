//! Reminders about saved messages.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::DueReminders;
use photon_client::KeptReminders;
use photon_client::Reminder;
use photon_client::SavedError;
use photon_client::SavedRef;
use photon_client::reminders;
use photon_client::set_reminder;
use photon_client::take_reminders;

use super::*;
use crate::client_port::RemindersPort;

impl RemindersPort for RealPort {
    fn reminders(&self) -> BoxFuture<'static, Result<Vec<Reminder>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            reminders(&signed_in)
                .await
                .map_err(|error| failed("Reading the reminders", &error))
        })
    }

    fn set_reminder(
        &self,
        id: SavedRef,
        at: Option<u64>,
    ) -> BoxFuture<'static, Result<KeptReminders, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            set_reminder(&signed_in, &id, at)
                .await
                .map_err(|error| failed("Setting a reminder", &error))
        })
    }

    fn take_reminders(&self, now: u64) -> BoxFuture<'static, Result<DueReminders, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            take_reminders(&signed_in, now)
                .await
                .map_err(|error| failed("Reading the reminders", &error))
        })
    }
}

fn failed(operation: &'static str, error: &SavedError) -> ClientPortError {
    ClientPortError::Failed {
        operation,
        source: cause(error),
    }
}
