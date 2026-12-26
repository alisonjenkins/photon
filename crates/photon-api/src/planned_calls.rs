//! Calls planned for a time: the message that plans one, and who comes.
//!
//! A plan is a message in the room, and an answer to it is an ordinary reaction, ✅ or ❌, so
//! people on other clients see both and can answer too.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::ids::EventId;
use crate::scheduled::NotScheduled;
use crate::scheduled::SendAt;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TimelineError;

/// How long a planned call may be said to take, in minutes, to pick from.
pub const LENGTHS: [u32; 4] = [15, 30, 60, 120];

/// The length offered first.
pub const USUAL_LENGTH: u32 = 30;

/// An answer to a planned call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attendance {
    Going,
    CannotGo,
}

impl Attendance {
    /// The reaction that says so.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Going => "\u{2705}",
            Self::CannotGo => "\u{274c}",
        }
    }

    /// The other answer: one person gives one.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Going => Self::CannotGo,
            Self::CannotGo => Self::Going,
        }
    }
}

/// Who gave one answer to a planned call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttendanceRow {
    pub count: u32,
    /// This account gave it.
    pub mine: bool,
    /// Who gave it, in words: "You, Bob and 2 others". `None` while nobody did.
    pub who: Option<Arc<str>>,
}

/// A planned call, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedCallRow {
    /// What it is about, on one line.
    pub title: Arc<str>,
    /// When, where this user is: "Friday 25 December 2026 at 09:00, for 30 minutes".
    pub when: Arc<str>,
    pub going: AttendanceRow,
    pub cannot_go: AttendanceRow,
    /// Its time has passed, so there is nothing to answer or to join.
    pub over: bool,
}

/// A call to plan.
#[derive(Clone, PartialEq, Eq)]
pub struct NewPlannedCall {
    /// What it is about. A blank one is "Call".
    pub title: String,
    pub at: SendAt,
    pub minutes: u32,
}

// What people write stays out of logs.
impl fmt::Debug for NewPlannedCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewPlannedCall")
            .field("minutes", &self.minutes)
            .finish_non_exhaustive()
    }
}

/// Why a call was not planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotPlanned {
    /// The time is none to plan a call at.
    Time(NotScheduled),
    /// The room did not take the message. The core's log says why.
    NotSent,
}

impl fmt::Display for NotPlanned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Time(why) => why.fmt(f),
            Self::NotSent => f.write_str(tr!("The call could not be planned. The log has details.")),
        }
    }
}

/// Planned calls of the open room.
pub trait PlannedCallsApi: Sized {
    /// Plan `call` in the open room.
    ///
    /// # Errors
    /// [`NotPlanned`]: what to say of the time that was picked or typed, or that no room is open.
    fn plan_call(
        &self,
        session: &Session<SignedIn>,
        call: &NewPlannedCall,
    ) -> Result<BoxFuture<Result<(), NotPlanned>>, NotPlanned>;

    /// Answer the planned call `event`, or take the answer back when it was given before. It
    /// replaces the other answer. `None` when `event` is no planned call that can be answered.
    ///
    /// Who goes is reminded ten minutes before ([`crate::reminders`]), unless a reminder of the
    /// message waits already; who does not go any more is not.
    fn answer_planned_call(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
        answer: Attendance,
    ) -> Option<BoxFuture<Result<(), TimelineError>>>;
}
