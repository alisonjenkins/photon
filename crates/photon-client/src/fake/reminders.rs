//! Reminders about saved messages in the fake.

use super::FakeClient;
use super::FakeError;
use super::Operation;
use crate::DueReminders;
use crate::KeptReminders;
use crate::Reminder;
use crate::SavedRef;

impl FakeClient {
    /// The reminders, given ones too.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Saved`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn reminders(&self) -> Result<Vec<Reminder>, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Saved)?;
        Self::signed_in(&state, Operation::Saved)?;
        Ok(state.reminders.clone())
    }

    /// Remind of the message `id` at `at`, saving it if it is not; with `None`, not at all.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::SetSaved`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn set_reminder(
        &self,
        id: &SavedRef,
        at: Option<u64>,
    ) -> Result<KeptReminders, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::SetSaved)?;
        Self::signed_in(&state, Operation::SetSaved)?;
        state.reminders.retain(|reminder| reminder.id != *id);
        if let Some(at) = at {
            state.reminders.push(Reminder {
                id: id.clone(),
                at,
                given: false,
            });
            if !state.saved_later.contains(id) {
                state.saved_later.push(id.clone());
            }
        }
        Ok(KeptReminders {
            saved: state.saved_later.iter().rev().cloned().collect(),
            reminders: state.reminders.clone(),
        })
    }

    /// The reminders to give at `now`, which are marked as given.
    ///
    /// # Errors
    /// The failure scripted for [`Operation::Saved`].
    #[allow(clippy::unused_async, reason = "same shape as the real async API")]
    pub async fn take_reminders(&self, now: u64) -> Result<DueReminders, FakeError> {
        let mut state = self.state();
        Self::check(&mut state, Operation::Saved)?;
        Self::signed_in(&state, Operation::Saved)?;
        let mut due = Vec::new();
        for reminder in &mut state.reminders {
            if !reminder.given && reminder.at <= now {
                reminder.given = true;
                due.push(reminder.id.clone());
            }
        }
        Ok(DueReminders {
            due,
            reminders: state.reminders.clone(),
        })
    }
}
