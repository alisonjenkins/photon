//! How a poll reads on its row, and what a press on an answer votes for.

use photon_api::polls::AnswerVotes;
use photon_api::polls::NewPoll;
use photon_api::polls::PollAnswerRow;
use photon_api::polls::PollRow;
use photon_client::Poll;
use photon_text::tr;
use photon_text::trn;

use crate::reactors::people;

fn votes(count: u32) -> String {
    match count {
        0 => tr!("No votes yet").to_owned(),
        many => trn!(many, "1 vote", "{n} votes"),
    }
}

/// `part` of `whole` in percent, rounded.
fn percent(part: u32, whole: u32) -> u8 {
    let whole = u64::from(whole);
    u64::from(part)
        .saturating_mul(100)
        .saturating_add(whole / 2)
        .checked_div(whole)
        .and_then(|percent| u8::try_from(percent.min(100)).ok())
        .unwrap_or(0)
}

fn standing(poll: &Poll, shown: bool) -> String {
    let people = votes(poll.voters);
    if poll.ended {
        return tr!("Poll ended. {people}.", people = people);
    }
    let mut said = vec![format!("{people}.")];
    if poll.max_choices > 1 {
        let all = u32::try_from(poll.answers.len()).unwrap_or(u32::MAX);
        said.push(if poll.max_choices >= all {
            tr!("Pick any number.").to_owned()
        } else {
            tr!("Pick up to {most}.", most = poll.max_choices)
        });
    }
    if !shown {
        said.push(tr!("Results show when the poll ends.").to_owned());
    }
    said.join(" ")
}

/// The row of `poll`. `sent` once the server has it; `own` when this account started it.
#[must_use]
pub fn poll_row(poll: &Poll, sent: bool, own: bool) -> PollRow {
    let shown = poll.disclosed || poll.ended;
    let most = poll.answers.iter().map(|answer| answer.votes).max();
    PollRow {
        question: poll.question.as_str().into(),
        answers: poll
            .answers
            .iter()
            .map(|answer| PollAnswerRow {
                id: answer.id.as_str().into(),
                text: answer.text.as_str().into(),
                mine: answer.mine,
                votes: shown.then(|| AnswerVotes {
                    count: answer.votes,
                    percent: percent(answer.votes, poll.voters),
                    winner: poll.ended && answer.votes > 0 && Some(answer.votes) == most,
                }),
                who: (shown && answer.votes > 0).then(|| {
                    let who = people(answer.mine, &answer.others, answer.votes);
                    tr!("{who} voted for this", who = who).into()
                }),
            })
            .collect(),
        standing: standing(poll, shown).into(),
        several: poll.max_choices > 1,
        open: sent && !poll.ended,
        can_end: sent && own && !poll.ended,
    }
}

/// The whole vote once `answer` of `poll` is pressed.
///
/// The answers picked so far with it added, or without it when it was picked. `None` when the
/// press changes nothing: the poll takes no vote, or as many as may be are picked.
#[must_use]
pub fn vote_after(poll: &Poll, answer: &str) -> Option<Vec<String>> {
    if poll.ended {
        return None;
    }
    let pressed = poll.answers.iter().find(|other| other.id == answer)?;
    let mut picked: Vec<String> = poll
        .answers
        .iter()
        .filter(|other| other.mine && other.id != pressed.id)
        .map(|other| other.id.clone())
        .collect();
    if pressed.mine {
        return Some(picked);
    }
    if poll.max_choices <= 1 {
        picked.clear();
    } else if picked.len() >= usize::try_from(poll.max_choices).unwrap_or(usize::MAX) {
        return None;
    }
    picked.push(pressed.id.clone());
    Some(picked)
}

/// `poll` as it is sent: trimmed, without its blank answers.
#[must_use]
pub fn poll_to_send(poll: &NewPoll) -> photon_client::NewPoll {
    let answers: Vec<String> = poll
        .answers
        .iter()
        .map(|answer| answer.trim().to_owned())
        .filter(|answer| !answer.is_empty())
        .collect();
    photon_client::NewPoll {
        question: poll.question.trim().to_owned(),
        max_choices: if poll.several {
            u32::try_from(answers.len()).unwrap_or(u32::MAX)
        } else {
            1
        },
        disclosed: !poll.hidden,
        answers,
    }
}

/// What a poll says where there is room for one line.
#[must_use]
pub fn poll_text(poll: &Poll) -> String {
    tr!("Poll: {question}", question = poll.question)
}

#[cfg(test)]
mod tests {
    use photon_client::PollAnswer;

    use super::*;

    fn poll(max_choices: u32, answers: &[(&str, u32, bool)]) -> Poll {
        Poll {
            question: "Lunch?".to_owned(),
            answers: answers
                .iter()
                .map(|&(id, votes, mine)| PollAnswer {
                    id: id.to_owned(),
                    text: id.to_owned(),
                    votes,
                    mine,
                    others: Vec::new(),
                })
                .collect(),
            max_choices,
            disclosed: true,
            voters: 3,
            ended: false,
        }
    }

    #[test]
    fn a_press_replaces_the_only_choice_and_a_second_press_takes_it_back() {
        let one = poll(1, &[("a", 1, true), ("b", 0, false)]);
        assert_eq!(vote_after(&one, "b"), Some(vec!["b".to_owned()]));
        assert_eq!(vote_after(&one, "a"), Some(Vec::new()));
        assert_eq!(vote_after(&one, "gone"), None);
    }

    #[test]
    fn several_choices_add_up_to_the_most_allowed() {
        let two = poll(2, &[("a", 1, true), ("b", 0, false), ("c", 0, false)]);
        let both = vote_after(&two, "b");
        assert_eq!(both, Some(vec!["a".to_owned(), "b".to_owned()]));
        let full = poll(2, &[("a", 1, true), ("b", 1, true), ("c", 0, false)]);
        assert_eq!(vote_after(&full, "c"), None);
    }

    #[test]
    fn an_ended_poll_takes_no_vote_and_names_its_winners() {
        let mut ended = poll(1, &[("a", 2, false), ("b", 1, true)]);
        ended.ended = true;
        ended.disclosed = false;
        assert_eq!(vote_after(&ended, "a"), None);
        let row = poll_row(&ended, true, true);
        assert!(!row.open && !row.can_end);
        assert_eq!(&*row.standing, "Poll ended. 3 votes.");
        let shown: Vec<_> = row.answers.iter().filter_map(|answer| answer.votes).collect();
        let said: Vec<_> = shown.iter().map(|votes| (votes.percent, votes.winner)).collect();
        assert_eq!(said, [(67, true), (33, false)]);
    }

    #[test]
    fn a_hidden_poll_keeps_its_votes_back_until_it_ends() {
        let mut hidden = poll(2, &[("a", 2, false), ("b", 1, true)]);
        hidden.disclosed = false;
        let row = poll_row(&hidden, true, false);
        assert!(row.answers.iter().all(|answer| answer.votes.is_none()));
        assert_eq!(
            &*row.standing,
            "3 votes. Pick any number. Results show when the poll ends."
        );
    }

    #[test]
    fn who_voted_is_told_unless_the_poll_keeps_it_back() {
        let mut told = poll(1, &[("a", 3, true), ("b", 0, false)]);
        if let Some(answer) = told.answers.first_mut() {
            answer.others = vec![photon_client::Reactor {
                user_id: "@bob:example.org".to_owned(),
                display_name: Some("Bob".to_owned()),
            }];
        }
        let who = |poll: &Poll| -> Vec<Option<String>> {
            let row = poll_row(poll, true, false);
            row.answers
                .iter()
                .map(|answer| answer.who.as_deref().map(ToOwned::to_owned))
                .collect()
        };
        let said = "You, Bob and 1 other voted for this".to_owned();
        assert_eq!(who(&told), [Some(said), None]);
        told.disclosed = false;
        assert_eq!(who(&told), [None, None]);
        told.ended = true;
        assert!(who(&told).iter().any(Option::is_some));
    }

    #[test]
    fn a_poll_goes_out_trimmed_and_without_blank_answers() {
        let typed = NewPoll {
            question: " Lunch? ".to_owned(),
            answers: vec!["Yes ".to_owned(), " ".to_owned(), "No".to_owned()],
            several: true,
            hidden: true,
        };
        let sent = poll_to_send(&typed);
        assert_eq!(sent.question, "Lunch?");
        assert_eq!(sent.answers, ["Yes", "No"]);
        assert_eq!((sent.max_choices, sent.disclosed), (2, false));
    }

    #[test]
    fn nobody_votes_in_a_poll_the_server_does_not_have() {
        let row = poll_row(&poll(1, &[("a", 0, false)]), false, true);
        assert!(!row.open && !row.can_end);
    }
}
