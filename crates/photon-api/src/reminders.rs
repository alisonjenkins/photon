//! Reminders about messages, given as a notification at a time the user picks.
//!
//! A reminder is kept with the saved messages ([`crate::saved`]), so it goes with the account
//! to each of its devices, and a message with one is saved.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::EventId;
use crate::Observable;
use crate::RoomId;
use crate::saved::SaveFailed;
use crate::scheduled::NotScheduled;
use crate::scheduled::SendAt;
use crate::scheduled::SendChoice;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// One reminder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderRow {
    pub event: EventId,
    /// "Reminder on Friday 25 December 2026 at 09:00", or that it was given then.
    pub line: Arc<str>,
    /// It is still to be given.
    pub waits: bool,
}

/// The reminders there are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemindersVm {
    pub rows: Arc<[ReminderRow]>,
}

impl RemindersVm {
    /// The reminder about `event`.
    #[must_use]
    pub fn of(&self, event: &EventId) -> Option<&ReminderRow> {
        self.rows.iter().find(|row| row.event == *event)
    }
}

/// Why a reminder was not set. `Display` is the line to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderFailed {
    /// No reminder can be set at such a time.
    Time(NotScheduled),
    /// The saved messages did not change.
    Saved(SaveFailed),
}

impl fmt::Display for ReminderFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Time(why) => why.fmt(f),
            Self::Saved(why) => why.fmt(f),
        }
    }
}

/// Being reminded of messages.
pub trait RemindersApi: Sized {
    /// The reminders there are.
    fn reminders(&self) -> &Observable<RemindersVm>;

    /// Read which reminders there are. A GUI asks once someone signs in.
    fn read_reminders(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// The times to offer now. Ask again each time they are shown.
    fn remind_choices(&self) -> Vec<SendChoice>;

    /// Remind the user of `event` of `room` at `at`, in place of any earlier time, and save the
    /// message; with `None`, not any more.
    fn set_reminder(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
        event: &EventId,
        at: Option<&SendAt>,
    ) -> BoxFuture<Result<(), ReminderFailed>>;

    /// How long until [`Self::give_reminders`] should be called; `None` while no reminder
    /// waits. Ask again after each call, and when [`Self::reminders`] changes.
    fn next_reminder(&self) -> Option<Duration>;

    /// Notify about the messages whose time has come.
    fn give_reminders(&self, session: &Session<SignedIn>) -> BoxFuture<()>;
}
