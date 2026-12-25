//! Reminders about saved messages.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::DueReminders;
use photon_client::KeptReminders;
use photon_client::Reminder;
use photon_client::SavedRef;

use super::*;
use crate::client_port::RemindersPort;

impl RemindersPort for FakePort {
    fn reminders(&self) -> BoxFuture<'static, Result<Vec<Reminder>, ClientPortError>> {
        self.log_request("reminders");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .reminders()
                .await
                .map_err(|error| map_error("Reading the reminders", error))
        })
    }

    fn set_reminder(
        &self,
        id: SavedRef,
        at: Option<u64>,
    ) -> BoxFuture<'static, Result<KeptReminders, ClientPortError>> {
        self.log_request("set_reminder");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_reminder(&id, at)
                .await
                .map_err(|error| map_error("Setting a reminder", error))
        })
    }

    fn take_reminders(&self, now: u64) -> BoxFuture<'static, Result<DueReminders, ClientPortError>> {
        self.log_request("take_reminders");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .take_reminders(now)
                .await
                .map_err(|error| map_error("Reading the reminders", error))
        })
    }
}
