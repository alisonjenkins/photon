//! Reminders about saved messages.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::DueReminders;
use photon_client::KeptReminders;
use photon_client::Reminder;
use photon_client::SavedRef;
use photon_core::client_port::RemindersPort;

use super::*;

impl RemindersPort for WebClientPort {
    fn reminders(&self) -> BoxFuture<'static, Result<Vec<Reminder>, ClientPortError>> {
        self.forward("Reading the reminders", move |port| port.reminders())
    }

    fn set_reminder(
        &self,
        id: SavedRef,
        at: Option<u64>,
    ) -> BoxFuture<'static, Result<KeptReminders, ClientPortError>> {
        self.forward("Setting a reminder", move |port| port.set_reminder(id, at))
    }

    fn take_reminders(&self, now: u64) -> BoxFuture<'static, Result<DueReminders, ClientPortError>> {
        self.forward("Reading the reminders", move |port| port.take_reminders(now))
    }
}
