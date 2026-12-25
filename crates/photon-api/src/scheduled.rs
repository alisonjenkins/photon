//! Messages to send later.
//!
//! The core keeps them in the client's own encrypted store until their time and sends them
//! while the app runs: the homeserver has no part in it, so nothing goes while the app is
//! closed. One whose time passed unseen is held back rather than sent hours late.

use photon_text::tr;
use photon_text::trn;
use std::sync::Arc;
use std::time::Duration;

use crate::DraftId;
use crate::RoomId;
use crate::observable::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// One message that waits, for as long as the app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScheduledId(pub u64);

/// When to send a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendAt {
    /// At this time, in milliseconds since the Unix epoch.
    At(u64),
    /// At the time the user typed: a time such as `17:30`, the next there is, or a day and a
    /// time such as `2026-12-25 09:00`.
    Typed(String),
}

/// A time the user can pick with one press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendChoice {
    /// What it reads as, with the time it means: "Tomorrow at 09:00".
    pub label: Arc<str>,
    pub at: SendAt,
}

/// How a message to send later stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledState {
    /// It goes when its time comes.
    Waiting,
    /// It is on its way.
    Sending,
    /// The app was not running at its time, so it was not sent.
    Missed,
    /// It could not be sent.
    NotSent,
    /// The app closed while it was on its way, so nobody can say whether it went.
    Unsure,
}

impl ScheduledState {
    /// The words for one that needs the user; `None` while all is well.
    #[must_use]
    pub fn problem(self) -> Option<&'static str> {
        match self {
            Self::Waiting | Self::Sending => None,
            Self::Missed => Some(tr!("Photon was not running at this time, so it was not sent.")),
            Self::NotSent => Some(tr!("It could not be sent.")),
            Self::Unsure => {
                Some(tr!("Photon closed while sending it. Look in the room to see if it was sent."))
            }
        }
    }
}

/// One message to send later.
#[derive(Clone, PartialEq, Eq)]
pub struct ScheduledRow {
    pub id: ScheduledId,
    /// Where it was written, and where it goes: a room's composer or a thread's.
    pub draft: DraftId,
    pub room: RoomId,
    /// The start of its text.
    pub text: Arc<str>,
    /// When it goes, such as "Friday 25 December 2026 at 09:00".
    pub when: Arc<str>,
    pub state: ScheduledState,
}

// What the user wrote stays out of logs.
impl std::fmt::Debug for ScheduledRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScheduledRow")
            .field("id", &self.id)
            .field("room", &self.room)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// The messages to send later, the next one first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduledVm {
    pub rows: Arc<[ScheduledRow]>,
}

impl ScheduledVm {
    /// The line that says what waits, for beside the composer; `None` when nothing does.
    #[must_use]
    pub fn summary(&self) -> Option<String> {
        let held = self
            .rows
            .iter()
            .filter(|row| row.state.problem().is_some())
            .count();
        let waits = self.rows.len().saturating_sub(held);
        let waiting = match waits {
            0 => None,
            many => Some(trn!(
                many,
                tr!("1 message waits to be sent later."),
                "{n} messages wait to be sent later."
            )),
        };
        let held = match held {
            0 => None,
            many => Some(trn!(
                many,
                tr!("1 message was not sent at its time."),
                "{n} messages were not sent at their time."
            )),
        };
        match (held, waiting) {
            (Some(held), Some(waiting)) => Some(format!("{held} {waiting}")),
            (held, waiting) => held.or(waiting),
        }
    }
}

/// Why a message was not put aside to send later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotScheduled {
    /// The draft holds no text.
    Empty,
    /// The draft holds a file, which is not kept.
    HasFile,
    /// The draft is a command.
    Command,
    /// What was typed is no time.
    NotATime,
    /// The time has passed.
    Past,
    /// It is more than a year away.
    TooFar,
    /// As many wait as may.
    TooMany,
    /// It could not be written down, and is back in the composer.
    NotKept,
}

impl std::fmt::Display for NotScheduled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => tr!("Write a message first."),
            Self::HasFile => tr!("A file cannot be sent later. Send it now, or remove it."),
            Self::Command => tr!("A command cannot be sent later."),
            Self::NotATime => tr!("Write a time such as 17:30, or a day and a time such as 2026-12-25 09:00."),
            Self::Past => tr!("That time has passed."),
            Self::TooFar => tr!("Pick a time within a year."),
            Self::TooMany => tr!("Too many messages wait already."),
            Self::NotKept => tr!("The message could not be kept, so it is back in the composer."),
        })
    }
}

impl std::error::Error for NotScheduled {}

/// What the core offers for messages to send later.
pub trait ScheduledApi: Sized {
    /// The messages to send later.
    fn scheduled(&self) -> &Observable<ScheduledVm>;

    /// The times to offer now. Ask again each time they are shown.
    fn send_choices(&self) -> Vec<SendChoice>;

    /// Put the text of `draft` aside to send `at` its time, and empty the draft. The future
    /// writes it down; when that fails the text is back in the draft.
    ///
    /// # Errors
    /// [`NotScheduled`] when nothing changed.
    fn schedule(
        &self,
        s: &Session<SignedIn>,
        draft: &DraftId,
        at: &SendAt,
    ) -> Result<BoxFuture<Result<(), NotScheduled>>, NotScheduled>;

    /// Bring back what was put aside before, once per session, as it starts.
    fn read_scheduled(&self, s: &Session<SignedIn>) -> BoxFuture<()>;

    /// How long to wait before the next [`Self::send_due`]; `None` when no message waits. Never
    /// more than a minute, as a computer that slept does not count that time as waited. Ask
    /// again after each call and when [`Self::scheduled`] changed.
    fn next_scheduled(&self) -> Option<Duration>;

    /// Send every message whose time has come, and hold back those that are long past it.
    fn send_due(&self, s: &Session<SignedIn>) -> BoxFuture<()>;

    /// Send message `id` now, whatever its time. `None` when it is on its way or gone.
    fn send_scheduled_now(&self, s: &Session<SignedIn>, id: ScheduledId) -> Option<BoxFuture<()>>;

    /// Do not send message `id`: put its text back in the draft it came from, after anything
    /// written there since. The draft, and the future that writes the change down; `None` when
    /// it is on its way or gone.
    fn take_back_scheduled(
        &self,
        s: &Session<SignedIn>,
        id: ScheduledId,
    ) -> Option<(DraftId, BoxFuture<()>)>;

    /// Drop message `id` and its text. `None` when it is on its way or gone.
    fn drop_scheduled(&self, s: &Session<SignedIn>, id: ScheduledId) -> Option<BoxFuture<()>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(states: &[ScheduledState]) -> ScheduledVm {
        let rows = states.iter().map(|state| ScheduledRow {
            id: ScheduledId(0),
            draft: DraftId::Composer(RoomId::new("!room")),
            room: RoomId::new("!room"),
            text: "secret plans".into(),
            when: "Friday".into(),
            state: *state,
        });
        ScheduledVm {
            rows: rows.collect(),
        }
    }

    #[test]
    fn the_line_says_first_what_went_wrong() {
        use ScheduledState::Missed;
        use ScheduledState::Waiting;
        let line = |states: &[ScheduledState]| vm(states).summary().unwrap_or_default();
        assert_eq!(line(&[]), "");
        assert_eq!(line(&[Waiting]), "1 message waits to be sent later.");
        assert_eq!(line(&[Waiting, Waiting]), "2 messages wait to be sent later.");
        assert_eq!(
            line(&[Waiting, Missed]),
            "1 message was not sent at its time. 1 message waits to be sent later."
        );
    }

    #[test]
    fn what_was_written_is_not_in_the_debug_text() {
        assert!(!format!("{:?}", vm(&[ScheduledState::Waiting])).contains("secret"));
    }
}
