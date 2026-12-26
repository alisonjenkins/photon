//! Polls: one drawn in its message, and the cards that start one and ask before ending one.
//!
//! The area keeps only what is being typed and which card is open; the core counts the votes
//! ([`photon_api::polls`]).

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::container;
use iced::widget::progress_bar;
use iced::widget::row;
use iced::widget::text;
use iced::widget::tooltip;
use photon_api::EventId;
use photon_api::polls::MAX_ANSWERS;
use photon_api::polls::MIN_ANSWERS;
use photon_api::polls::NewPoll;
use photon_api::polls::PollAnswerRow;
use photon_api::polls::PollRow;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::focusable_checkbox;
use crate::look;
use crate::shell::Message;
use crate::timeline::chip_style;

/// The composer's button that opens the card to start a poll.
pub const POLL: &str = "Poll";

/// The card's title.
pub const TITLE: &str = "Start a poll";

/// The card's button that sends the poll.
pub const START: &str = "Start poll";

/// The card's button for one more answer.
pub const ADD_ANSWER: &str = "Add an answer";

/// The button on one's own running poll, which asks first.
pub const END_POLL: &str = "End poll";

/// The button on the card that asks.
pub const END_NOW: &str = "End it now";

/// The card shown before a poll ends.
pub const END_ASK: &str = "End this poll? Everyone sees the results, and nobody can vote after.";

/// The question's field, which takes focus when the card opens.
pub const QUESTION_FIELD: &str = "poll-question";

/// How wide a poll grows in its message.
const WIDTH: f32 = 420.0;

/// How wide the words of who voted grow.
const WHO_WIDTH: f32 = 260.0;

/// What polls react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollsMsg {
    /// A press on an answer of the poll `event`.
    Vote { event: EventId, answer: Arc<str> },
    /// Ask before ending this poll.
    AskEnd(EventId),
    /// The user said yes.
    End,
    /// Open the card to start a poll.
    Open,
    /// Text typed into the question.
    Question(String),
    /// Text typed into an answer, by its place.
    Answer(usize, String),
    AddAnswer,
    /// People may pick several answers.
    Several(bool),
    /// The votes are kept back until the poll ends.
    Hidden(bool),
    /// Start the poll as typed.
    Start,
    /// It was started, or could not be.
    Started(bool),
    /// Close the open card.
    Close,
}

const fn send(message: PollsMsg) -> Message {
    Message::Polls(message)
}

/// The open card.
#[derive(Debug)]
enum Card {
    New {
        poll: NewPoll,
        sending: bool,
        failed: bool,
    },
    End(EventId),
}

/// The poll cards as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct PollsArea {
    card: Option<Card>,
}

impl PollsArea {
    /// Whether a card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Open the card to start a poll.
    pub fn open(&mut self) {
        self.card = Some(Card::New {
            poll: NewPoll {
                answers: vec![String::new(); MIN_ANSWERS],
                ..NewPoll::default()
            },
            sending: false,
            failed: false,
        });
    }

    /// Ask before ending the poll `event`.
    pub fn ask_end(&mut self, event: EventId) {
        self.card = Some(Card::End(event));
    }

    /// The poll the user agreed to end; closes the card.
    pub fn take_end(&mut self) -> Option<EventId> {
        match self.card.take() {
            Some(Card::End(event)) => Some(event),
            other => {
                self.card = other;
                None
            }
        }
    }

    pub fn close(&mut self) {
        self.card = None;
    }

    /// Change the poll being typed with `change`.
    pub fn edit(&mut self, change: impl FnOnce(&mut NewPoll)) {
        if let Some(Card::New { poll, .. }) = &mut self.card {
            change(poll);
        }
    }

    /// The poll to start, once, if it is ready and not on its way.
    pub fn take_new(&mut self) -> Option<NewPoll> {
        match &mut self.card {
            Some(Card::New {
                poll,
                sending,
                failed,
            }) if !*sending && poll.is_ready() => {
                *sending = true;
                *failed = false;
                Some(poll.clone())
            }
            _ => None,
        }
    }

    /// The poll went out: close its card. Or it did not: say so, and keep what was typed.
    pub fn started(&mut self, went: bool) {
        if let Some(Card::New {
            sending, failed, ..
        }) = &mut self.card
        {
            if went && *sending {
                self.card = None;
            } else {
                *sending = false;
                *failed = !went;
            }
        }
    }

    /// The card, or `None` while none is open.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let lines = match self.card.as_ref()? {
            Card::New {
                poll,
                sending,
                failed,
            } => new_card(poll, *sending, *failed),
            Card::End(_) => column![
                text(tr(END_ASK)),
                row![
                    focusable_button(text(tr(END_NOW)), send(PollsMsg::End)),
                    focusable_button(text(tr!("Keep it open")), send(PollsMsg::Close))
                        .style(look::secondary),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .boxed(),
        };
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(WIDTH))
                .boxed(),
        )
    }
}

fn new_card(poll: &NewPoll, sending: bool, failed: bool) -> Element<'_, Message> {
    let mut lines = Column::<Element<'_, Message>>::new()
        .spacing(10)
        .push(text(tr(TITLE)).size(20).boxed())
        .push(
            text_input(tr!("Question"), &poll.question)
                .id(QUESTION_FIELD)
                .on_input(|value| send(PollsMsg::Question(value)))
                .on_submit(send(PollsMsg::Start))
                .boxed(),
        );
    for (index, answer) in poll.answers.iter().enumerate() {
        let label = tr!("Answer {number}", number = index.saturating_add(1));
        lines = lines.push(
            text_input(label, answer)
                .on_input(move |value| send(PollsMsg::Answer(index, value)))
                .on_submit(send(PollsMsg::Start))
                .boxed(),
        );
    }
    if poll.answers.len() < MAX_ANSWERS {
        lines = lines.push(
            focusable_button(text(tr(ADD_ANSWER)), send(PollsMsg::AddAnswer))
                .style(look::ghost)
                .boxed(),
        );
    }
    lines = lines
        .push(focusable_checkbox(
            tr!("People can pick several answers"),
            poll.several,
            |on| send(PollsMsg::Several(on)),
        ))
        .push(focusable_checkbox(
            tr!("Hide the votes until the poll ends"),
            poll.hidden,
            |on| send(PollsMsg::Hidden(on)),
        ));
    if failed {
        lines = lines.push(
            text(tr!("The poll could not be started."))
                .style(text::danger)
                .boxed(),
        );
    }
    let mut buttons = Row::<Element<'_, Message>>::new().spacing(8).align_y(Center);
    if sending {
        buttons = buttons.push(text(tr!("Starting…")).style(look::quiet_text).boxed());
    } else if poll.is_ready() {
        buttons = buttons.push(focusable_button(text(tr(START)), send(PollsMsg::Start)).boxed());
    } else {
        buttons = buttons.push(
            text(tr!("Ask something and give at least two answers."))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed(),
        );
    }
    let cancel = focusable_button(text(tr!("Cancel")), send(PollsMsg::Close)).style(look::secondary);
    // The line beside it can be long, which would squeeze the button.
    lines.push(buttons.push(cancel.boxed()).wrap().boxed()).boxed()
}

/// The poll of a message. `event` is the message's, where a press can act on it.
pub fn poll<'a>(poll: &PollRow, event: Option<&EventId>) -> Element<'a, Message> {
    let event_open = event.filter(|_| poll.open);
    let mut lines = Column::<Element<'_, Message>>::new()
        .spacing(6)
        .width(Fit.max(WIDTH))
        .push(
            text(poll.question.to_string())
                .size(look::size::MESSAGE)
                .boxed(),
        );
    for answer in poll.answers.iter() {
        lines = lines.push(answer_line(answer, event_open));
    }
    let mut foot = Row::<Element<'_, Message>>::new()
        .spacing(12)
        .align_y(Center)
        .push(
            text(poll.standing.to_string())
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed(),
        );
    if let Some(event) = event.filter(|_| poll.can_end) {
        foot = foot.push(
            focusable_button(
                text(tr(END_POLL)).size(look::size::SMALL),
                send(PollsMsg::AskEnd(event.clone())),
            )
            .padding([2, 8])
            .style(look::ghost)
            .boxed(),
        );
    }
    lines.push(foot.boxed()).boxed()
}

fn answer_line<'a>(answer: &PollAnswerRow, event: Option<&EventId>) -> Element<'a, Message> {
    let small = |line: String| text(line).size(look::size::SMALL).style(look::quiet_text);
    let mut first = Row::<Element<'_, Message>>::new()
        .spacing(8)
        .align_y(Center)
        .push(
            text(answer.text.to_string())
                .size(look::size::BODY)
                .width(Fill)
                .boxed(),
        );
    if answer.mine {
        first = first.push(small(tr!("Your vote").to_owned()).boxed());
    }
    let mut lines = Column::<Element<'_, Message>>::new().spacing(4).width(Fill);
    if let Some(votes) = answer.votes {
        let share = if votes.winner {
            tr!("Most votes, {percent}%", percent = votes.percent)
        } else {
            tr!("{percent}%", percent = votes.percent)
        };
        first = first.push(small(share).boxed());
        lines = lines
            .push(first.boxed())
            .push(
                progress_bar(0.0..=100.0, f32::from(votes.percent))
                    .girth(4)
                    .boxed(),
            );
    } else {
        lines = lines.push(first.boxed());
    }
    let mine = answer.mine;
    let line = match event {
        Some(event) => {
            let vote = PollsMsg::Vote {
                event: event.clone(),
                answer: Arc::clone(&answer.id),
            };
            focusable_button(lines, send(vote))
                .width(Fill)
                .padding([6, 10])
                .style(chip_style(mine))
                .boxed()
        }
        None => container(lines)
            .width(Fill)
            .padding([6, 10])
            .style(look::raised)
            .boxed(),
    };
    match &answer.who {
        Some(who) => who_voted(line, who),
        None => line,
    }
}

/// `line`, an answer, which says who picked it while the pointer rests on it.
fn who_voted<'a>(line: Element<'a, Message>, who: &str) -> Element<'a, Message> {
    let card = container(text(who.to_owned()).size(look::size::SMALL))
        .width(Fit.max(WHO_WIDTH))
        .padding([6, 10])
        .style(look::raised);
    tooltip(line, card)
        .position(tooltip::Position::Top)
        .gap(4)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced_test::simulator;
    use photon_api::polls::AnswerVotes;

    use super::*;

    fn lunch(open: bool, votes: Option<AnswerVotes>) -> PollRow {
        PollRow {
            question: Arc::from("Lunch?"),
            answers: Arc::from([PollAnswerRow {
                id: Arc::from("1"),
                text: Arc::from("Noodles"),
                mine: true,
                votes,
                who: votes.map(|_| Arc::from("You voted for this")),
            }]),
            standing: Arc::from("1 vote."),
            several: false,
            open,
            can_end: open,
        }
    }

    fn pressed(row: &PollRow, words: &str) -> Vec<Message> {
        let event = EventId::new("$poll");
        let mut ui = simulator(poll(row, Some(&event)));
        let _ = ui.click(words);
        ui.into_messages().collect()
    }

    #[test]
    fn a_press_on_an_answer_votes_for_it_while_the_poll_is_open() {
        let vote = Message::Polls(PollsMsg::Vote {
            event: EventId::new("$poll"),
            answer: Arc::from("1"),
        });
        let open = format!("{:?}", pressed(&lunch(true, None), "Noodles"));
        assert_eq!(open, format!("{:?}", [vote]));
        assert!(pressed(&lunch(false, None), "Noodles").is_empty());
    }

    #[test]
    fn votes_show_only_when_the_poll_gives_them() {
        let votes = AnswerVotes {
            count: 1,
            percent: 100,
            winner: true,
        };
        let shows = |row: &PollRow, words: &str| simulator(poll(row, None)).find(words).is_ok();
        assert!(shows(&lunch(false, Some(votes)), "Most votes, 100%"));
        assert!(!shows(&lunch(true, None), "Most votes, 100%"));
        assert!(shows(&lunch(true, None), "Your vote"));
    }

    #[test]
    fn a_poll_that_did_not_go_out_keeps_what_was_typed() {
        let mut area = PollsArea::default();
        area.open();
        assert_eq!(area.take_new(), None, "an empty poll was sent");
        area.edit(|poll| {
            poll.question = "Lunch?".to_owned();
            poll.answers = vec!["Yes".to_owned(), "No".to_owned()];
        });
        assert!(area.take_new().is_some());
        assert_eq!(area.take_new(), None, "sent twice");
        area.started(false);
        assert!(area.is_open() && area.take_new().is_some());
        area.started(true);
        assert!(!area.is_open());
    }
}
