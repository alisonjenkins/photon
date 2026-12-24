//! Polls: how one stands, voting in it, starting one and ending one's own.

use std::fmt;
use std::sync::Arc;

use crate::ids::EventId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::TimelineError;

/// The fewest answers a poll is started with.
pub const MIN_ANSWERS: usize = 2;

/// The most answers a poll can have.
pub const MAX_ANSWERS: usize = 20;

/// The poll of a row, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollRow {
    pub question: Arc<str>,
    pub answers: Arc<[PollAnswerRow]>,
    /// How it stands on one line: "3 votes. Pick up to 2.", "Poll ended. 3 votes."
    pub standing: Arc<str>,
    /// Several answers may be picked.
    pub several: bool,
    /// A press on an answer votes. `false` once the poll ended and until the server has it.
    pub open: bool,
    /// This account started the poll and may end it.
    pub can_end: bool,
}

/// One answer of a poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollAnswerRow {
    /// Names the answer to [`PollsApi::vote`].
    pub id: Arc<str>,
    pub text: Arc<str>,
    /// This account picked it.
    pub mine: bool,
    /// Its votes; `None` while the poll keeps them back.
    pub votes: Option<AnswerVotes>,
    /// Who picked it, in words: "You, Bob and 2 others voted for this". `None` while nobody
    /// did, and while the poll keeps its votes back.
    pub who: Option<Arc<str>>,
}

/// The votes for one answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerVotes {
    pub count: u32,
    /// Of the people who voted, how many picked it: 0 to 100.
    pub percent: u8,
    /// The poll ended and nothing has more votes.
    pub winner: bool,
}

/// A poll to start.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct NewPoll {
    pub question: String,
    /// Blank ones are left out.
    pub answers: Vec<String>,
    /// People may pick as many answers as they like, not one.
    pub several: bool,
    /// Keep the votes back until the poll ends.
    pub hidden: bool,
}

// What people write stays out of logs.
impl fmt::Debug for NewPoll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewPoll")
            .field("answers", &self.answers.len())
            .field("several", &self.several)
            .field("hidden", &self.hidden)
            .finish_non_exhaustive()
    }
}

impl NewPoll {
    /// It asks something and has enough answers to pick from.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        let answers = self.answers.iter().filter(|answer| !answer.trim().is_empty());
        !self.question.trim().is_empty() && (MIN_ANSWERS..=MAX_ANSWERS).contains(&answers.count())
    }
}

/// Polls of the open room.
pub trait PollsApi: Sized {
    /// Pick the answer `answer` of the poll `event`, or take it back. Where one answer is all
    /// one may have, a pick replaces the last. `None` when the poll takes no vote.
    fn vote(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
        answer: &str,
    ) -> Option<BoxFuture<Result<(), TimelineError>>>;

    /// End this account's poll `event`. `None` when it is not one it may end.
    fn end_poll(
        &self,
        session: &Session<SignedIn>,
        event: &EventId,
    ) -> Option<BoxFuture<Result<(), TimelineError>>>;

    /// Start `poll` in the open room. `None` unless [`NewPoll::is_ready`] and a room is open.
    fn create_poll(
        &self,
        session: &Session<SignedIn>,
        poll: &NewPoll,
    ) -> Option<BoxFuture<Result<(), TimelineError>>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poll_is_ready_with_a_question_and_two_answers() {
        let poll = |question: &str, answers: &[&str]| NewPoll {
            question: question.to_owned(),
            answers: answers.iter().map(|&answer| answer.to_owned()).collect(),
            ..NewPoll::default()
        };
        assert!(poll("Lunch?", &["Yes", "No", " "]).is_ready());
        assert!(!poll("Lunch?", &["Yes", " "]).is_ready());
        assert!(!poll(" ", &["Yes", "No"]).is_ready());
        assert!(!poll("Lunch?", &["a"; MAX_ANSWERS + 1]).is_ready());
    }
}
