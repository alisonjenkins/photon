//! Voting in polls, starting one and ending one.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::polls::PollsMsg;
use crate::polls::QUESTION_FIELD;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn polls(&mut self, message: PollsMsg) -> Task<Message> {
        match message {
            PollsMsg::Vote { event, answer } => return self.vote(&event, &answer),
            PollsMsg::AskEnd(event) => self.gui.polls.ask_end(event),
            PollsMsg::End => return self.end_poll(),
            PollsMsg::Open => {
                self.gui.polls.open();
                return iced::widget::operation::focus(QUESTION_FIELD);
            }
            PollsMsg::Question(question) => self.gui.polls.edit(|poll| poll.question = question),
            PollsMsg::Answer(index, answer) => self.gui.polls.edit(|poll| {
                if let Some(typed) = poll.answers.get_mut(index) {
                    *typed = answer;
                }
            }),
            PollsMsg::AddAnswer => self.gui.polls.edit(|poll| poll.answers.push(String::new())),
            PollsMsg::Several(on) => self.gui.polls.edit(|poll| poll.several = on),
            PollsMsg::Hidden(on) => self.gui.polls.edit(|poll| poll.hidden = on),
            PollsMsg::Start => return self.start_poll(),
            PollsMsg::Started(went) => {
                self.gui.polls.started(went);
                self.drain();
                self.refresh();
            }
            PollsMsg::Close => self.gui.polls.close(),
        }
        Task::none()
    }

    fn vote(&mut self, event: &EventId, answer: &str) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(voting) = self.core.vote(session, event, answer) else {
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, "voting in a poll");
        Task::perform(voting, |result| Message::TimelineActed {
            failed: tr!("Your vote was not sent. The log has details."),
            result,
        })
    }

    fn end_poll(&mut self) -> Task<Message> {
        let Some(event) = self.gui.polls.take_end() else {
            return Task::none();
        };
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(ending) = self.core.end_poll(session, &event) else {
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, "ending a poll");
        Task::perform(ending, |result| Message::TimelineActed {
            failed: tr!("The poll could not be ended. The log has details."),
            result,
        })
    }

    fn start_poll(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(poll) = self.gui.polls.take_new() else {
            return Task::none();
        };
        let Some(starting) = self.core.create_poll(session, &poll) else {
            self.gui.polls.started(false);
            return Task::none();
        };
        tracing::info!(answers = poll.answers.len(), "starting a poll");
        Task::perform(starting, |result| {
            Message::Polls(PollsMsg::Started(result.is_ok()))
        })
    }
}
