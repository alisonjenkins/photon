//! Polls (MSC3381): what one asks and how it stands, and voting in, creating and ending one.
//!
//! They go out as the unstable events, the ones every client reads in today's rooms.

use std::collections::HashSet;

use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::OwnedEventId;
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::events::poll::start::PollKind;
use matrix_sdk::ruma::events::poll::unstable_end::UnstablePollEndEventContent;
use matrix_sdk::ruma::events::poll::unstable_response::UnstablePollResponseEventContent;
use matrix_sdk::ruma::events::poll::unstable_start::NewUnstablePollStartEventContent;
use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollAnswer;
use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollAnswers;
use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollStartContentBlock;
use matrix_sdk::ruma::events::poll::unstable_start::UnstablePollStartEventContent;
use matrix_sdk_ui::timeline::PollState;
use matrix_sdk_ui::timeline::Timeline;

use crate::Reactor;
use crate::TimelineError;

/// A poll as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poll {
    pub question: String,
    pub answers: Vec<PollAnswer>,
    /// How many answers one person may pick; at least 1.
    pub max_choices: u32,
    /// The votes may be shown while the poll runs, not only once it ended.
    pub disclosed: bool,
    /// How many people voted.
    pub voters: u32,
    pub ended: bool,
}

/// One answer of a [`Poll`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PollAnswer {
    /// Names the answer in a vote.
    pub id: String,
    pub text: String,
    pub votes: u32,
    /// This account picked it.
    pub mine: bool,
    /// The others who picked it.
    pub others: Vec<Reactor>,
}

/// A poll to start.
#[derive(Clone, PartialEq, Eq)]
pub struct NewPoll {
    pub question: String,
    /// 1 to 20 answers.
    pub answers: Vec<String>,
    pub max_choices: u32,
    pub disclosed: bool,
}

// What people write stays out of logs.
impl std::fmt::Debug for NewPoll {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewPoll")
            .field("answers", &self.answers.len())
            .field("max_choices", &self.max_choices)
            .field("disclosed", &self.disclosed)
            .finish_non_exhaustive()
    }
}

fn count(many: usize) -> u32 {
    u32::try_from(many).unwrap_or(u32::MAX)
}

/// How the poll `state` stands for `own`.
#[must_use]
pub fn map_poll(state: &PollState, own: Option<&UserId>) -> Poll {
    let results = state.results();
    let voters: HashSet<_> = results.votes.values().flatten().collect();
    Poll {
        voters: count(voters.len()),
        max_choices: u32::try_from(results.max_selections).unwrap_or(u32::MAX).max(1),
        disclosed: results.kind == PollKind::Disclosed,
        ended: results.end_time.is_some(),
        answers: results
            .answers
            .into_iter()
            .map(|answer| {
                let voted = results.votes.get(&answer.id);
                PollAnswer {
                    votes: count(voted.map_or(0, Vec::len)),
                    mine: voted.is_some_and(|people| people.iter().any(|voter| Some(&**voter) == own)),
                    others: voted
                        .into_iter()
                        .flatten()
                        .filter(|voter| Some(&***voter) != own)
                        .map(|voter| Reactor {
                            user_id: voter.to_string(),
                            display_name: None,
                        })
                        .collect(),
                    id: answer.id,
                    text: answer.text,
                }
            })
            .collect(),
        question: results.question,
    }
}

/// The event that starts `poll`, with its words as text for clients without polls. `None` when
/// it has no answers or more than 20.
#[must_use]
pub fn poll_content(poll: &NewPoll) -> Option<NewUnstablePollStartEventContent> {
    use std::fmt::Write as _;
    let mut text = poll.question.clone();
    let mut answers = Vec::new();
    for (number, answer) in (1_u32..).zip(&poll.answers) {
        // Writing to a string cannot fail.
        let _ = write!(text, "\n{number}. {answer}");
        answers.push(UnstablePollAnswer::new(number.to_string(), answer));
    }
    let answers = UnstablePollAnswers::try_from(answers).ok()?;
    let mut start = UnstablePollStartContentBlock::new(&poll.question, answers);
    start.max_selections = UInt::from(poll.max_choices.max(1));
    start.kind = if poll.disclosed {
        PollKind::Disclosed
    } else {
        PollKind::Undisclosed
    };
    Some(NewUnstablePollStartEventContent::plain_text(text, start))
}

#[allow(clippy::result_large_err, reason = "the error every timeline call returns")]
fn parse(event_id: &str) -> Result<OwnedEventId, TimelineError> {
    EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
        event_id: event_id.to_owned(),
        source,
    })
}

async fn send(
    timeline: &Timeline,
    content: AnyMessageLikeEventContent,
) -> Result<(), TimelineError> {
    timeline
        .send(content)
        .await
        .map(|_handle| ())
        .map_err(|source| TimelineError::Send {
            room_id: timeline.room().room_id().to_string(),
            source,
        })
}

/// Vote for `answers` in the poll `event_id`, in place of any earlier vote.
pub async fn vote(
    timeline: &Timeline,
    event_id: &str,
    answers: Vec<String>,
) -> Result<(), TimelineError> {
    let vote = UnstablePollResponseEventContent::new(answers, parse(event_id)?);
    send(
        timeline,
        AnyMessageLikeEventContent::UnstablePollResponse(vote),
    )
    .await
}

/// End the poll `event_id`: later votes do not count.
pub async fn end(timeline: &Timeline, event_id: &str) -> Result<(), TimelineError> {
    let end = UnstablePollEndEventContent::new("The poll has ended.", parse(event_id)?);
    send(timeline, AnyMessageLikeEventContent::UnstablePollEnd(end)).await
}

/// Start `poll`.
pub async fn create(timeline: &Timeline, poll: &NewPoll) -> Result<(), TimelineError> {
    let start = poll_content(poll).ok_or_else(|| TimelineError::PollAnswers {
        room_id: timeline.room().room_id().to_string(),
        answers: poll.answers.len(),
    })?;
    let start = UnstablePollStartEventContent::New(start);
    send(
        timeline,
        AnyMessageLikeEventContent::UnstablePollStart(start),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lunch(answers: usize) -> NewPoll {
        NewPoll {
            question: "Lunch?".to_owned(),
            answers: (0..answers).map(|n| format!("Place {n}")).collect(),
            max_choices: 2,
            disclosed: false,
        }
    }

    #[test]
    #[allow(clippy::expect_used, reason = "a test that cannot serialise should stop")]
    fn a_poll_says_its_words_as_text_too_and_numbers_its_answers() {
        let content = poll_content(&lunch(2)).expect("a poll");
        let json = serde_json::to_value(&content).expect("content is JSON");
        let start = json
            .get("org.matrix.msc3381.poll.start")
            .expect("the poll is there");
        assert_eq!(
            json.get("org.matrix.msc1767.text"),
            Some(&"Lunch?\n1. Place 0\n2. Place 1".into())
        );
        assert_eq!(start.get("max_selections"), Some(&2.into()));
        assert_eq!(
            start.get("kind"),
            Some(&"org.matrix.msc3381.poll.undisclosed".into())
        );
    }

    #[test]
    fn a_poll_has_1_to_20_answers() {
        assert!(poll_content(&lunch(0)).is_none());
        assert!(poll_content(&lunch(20)).is_some());
        assert!(poll_content(&lunch(21)).is_none());
    }
}
