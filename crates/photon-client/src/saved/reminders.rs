//! Reminders about saved messages: a time kept beside a message's ids in the list.
//!
//! A reminder that was given stays in the list, marked, so that a device which is started later
//! does not give it again.

use super::Entry;
use super::List;
use super::SavedError;
use super::SavedRef;
use super::fetch;
use super::put;
use crate::SignedIn;

/// How long after its time a reminder another device has given is still given here: both may be
/// running, and the user may be at either.
const TOGETHER_MS: u64 = 2 * 60 * 1000;

/// A saved message and when to remind the user of it, in milliseconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: SavedRef,
    pub at: u64,
    /// One of the account's devices has given it.
    pub given: bool,
}

/// What the list holds after a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptReminders {
    /// The saved messages, the newest first.
    pub saved: Vec<SavedRef>,
    pub reminders: Vec<Reminder>,
}

/// The reminders whose time has come, and all there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReminders {
    pub due: Vec<SavedRef>,
    pub reminders: Vec<Reminder>,
}

/// The reminders, given ones too.
///
/// # Errors
/// As for [`super::saved_refs`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "saved.reminders", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn reminders(signed_in: &SignedIn) -> Result<Vec<Reminder>, SavedError> {
    Ok(fetch(signed_in).await?.reminders())
}

/// Remind the user of the message `id` at `at`, saving it if it is not; with `None`, not at
/// all.
///
/// # Errors
/// As for [`super::set_saved`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "saved.set_reminder", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn set_reminder(
    signed_in: &SignedIn,
    id: &SavedRef,
    at: Option<u64>,
) -> Result<KeptReminders, SavedError> {
    let mut list = fetch(signed_in).await?;
    if list.remind(id, at)? {
        put(signed_in, &list).await?;
    }
    Ok(KeptReminders {
        saved: list.refs(),
        reminders: list.reminders(),
    })
}

/// The reminders to give at `now`, which are marked as given.
///
/// # Errors
/// As for [`super::saved_refs`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "saved.take_reminders", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn take_reminders(signed_in: &SignedIn, now: u64) -> Result<DueReminders, SavedError> {
    let mut list = fetch(signed_in).await?;
    let before = list.clone();
    let due = list.take(now);
    if list != before
        && let Err(error) = put(signed_in, &list).await
    {
        // They are due all the same; another device may give them once more.
        tracing::warn!(%error, "reminders not marked as given");
    }
    Ok(DueReminders {
        due,
        reminders: list.reminders(),
    })
}

impl Entry {
    fn id(&self) -> SavedRef {
        SavedRef {
            room_id: self.room_id.clone(),
            event_id: self.event_id.clone(),
        }
    }
}

impl List {
    fn reminders(&self) -> Vec<Reminder> {
        let entries = self.messages.iter();
        entries
            .filter_map(|entry| {
                Some(Reminder {
                    id: entry.id(),
                    at: entry.remind_at?,
                    given: entry.reminded,
                })
            })
            .collect()
    }

    /// Set or drop the reminder of `id`; whether that changed the list.
    fn remind(&mut self, id: &SavedRef, at: Option<u64>) -> Result<bool, SavedError> {
        let added = at.is_some() && self.set(id, true)?;
        let Some(entry) = self.messages.iter_mut().find(|entry| entry.id() == *id) else {
            return Ok(false);
        };
        let changed = added || entry.reminded || entry.remind_at != at;
        entry.remind_at = at;
        entry.reminded = false;
        Ok(changed)
    }

    /// Those to give at `now`, marked as given.
    fn take(&mut self, now: u64) -> Vec<SavedRef> {
        let mut due = Vec::new();
        for entry in &mut self.messages {
            let Some(late) = entry.remind_at.and_then(|at| now.checked_sub(at)) else {
                continue;
            };
            if !entry.reminded || late <= TOGETHER_MS {
                entry.reminded = true;
                due.push(entry.id());
            }
        }
        due
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use serde_json::json;

    use super::*;

    fn id(event: &str) -> SavedRef {
        SavedRef {
            room_id: "!room:example.org".to_owned(),
            event_id: event.to_owned(),
        }
    }

    #[test]
    fn a_reminder_saves_its_message_and_is_kept_beside_its_ids() {
        let mut list = List::default();
        assert!(list.remind(&id("$1"), Some(5)).expect("set"));
        assert!(!list.remind(&id("$1"), Some(5)).expect("the same"));
        assert_eq!(
            serde_json::to_value(&list).expect("JSON"),
            json!({ "messages": [
                { "room_id": "!room:example.org", "event_id": "$1", "remind_at": 5 },
            ] })
        );
        assert!(list.remind(&id("$1"), None).expect("dropped"));
        assert!(list.reminders().is_empty());
        assert_eq!(list.refs(), [id("$1")], "it is still saved");
        assert!(!list.remind(&id("$2"), None).expect("nothing to drop"));
    }

    #[test]
    fn a_reminder_is_given_at_its_time_and_by_a_device_started_later_no_more() {
        let mut list = List::default();
        list.remind(&id("$1"), Some(1000)).expect("set");
        list.remind(&id("$2"), Some(9_000_000)).expect("set");
        assert!(list.take(999).is_empty());
        assert_eq!(list.take(1000), [id("$1")]);
        assert_eq!(list.take(31_000), [id("$1")], "another device that runs too");
        assert!(list.take(1000 + TOGETHER_MS + 1).is_empty());
        assert!(list.reminders().iter().any(|one| one.given && one.id == id("$1")));
        // A new time is a new reminder.
        list.remind(&id("$1"), Some(8_000_000)).expect("set");
        assert_eq!(list.take(8_500_000), [id("$1")], "one missed is given late");
    }
}
