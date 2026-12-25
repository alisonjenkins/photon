//! Reminders about saved messages.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::DueReminders;
use photon_client::KeptReminders;
use photon_client::Reminder;
use photon_client::SavedRef;
use photon_platform::BoxFuture;

use super::*;

/// Reminders about saved messages.
/// Part of [`ClientPort`].
pub trait RemindersPort {
    /// The reminders, given ones too.
    fn reminders(&self) -> BoxFuture<'static, Result<Vec<Reminder>, ClientPortError>> {
        unsupported("Reading the reminders")
    }

    /// Remind of the message `id` at `at`, in milliseconds since the Unix epoch, and save it;
    /// with `None`, not at all.
    fn set_reminder(
        &self,
        id: SavedRef,
        at: Option<u64>,
    ) -> BoxFuture<'static, Result<KeptReminders, ClientPortError>> {
        let _ = (id, at);
        unsupported("Setting a reminder")
    }

    /// The reminders to give at `now`, which are marked as given.
    fn take_reminders(&self, now: u64) -> BoxFuture<'static, Result<DueReminders, ClientPortError>> {
        let _ = now;
        unsupported("Reading the reminders")
    }
}

fn unsupported<T>(operation: &'static str) -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async move { Err(ClientPortError::Unsupported { operation }) })
}

impl<T: RemindersPort + ?Sized> RemindersPort for std::sync::Arc<T> {
    fn reminders(&self) -> BoxFuture<'static, Result<Vec<Reminder>, ClientPortError>> {
        T::reminders(self)
    }

    fn set_reminder(
        &self,
        id: SavedRef,
        at: Option<u64>,
    ) -> BoxFuture<'static, Result<KeptReminders, ClientPortError>> {
        T::set_reminder(self, id, at)
    }

    fn take_reminders(&self, now: u64) -> BoxFuture<'static, Result<DueReminders, ClientPortError>> {
        T::take_reminders(self, now)
    }
}
