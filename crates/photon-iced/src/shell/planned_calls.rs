//! Planning a call for a time, and answering one.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::planned_calls::Attendance;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::planned_calls::PlannedCallMsg;
use crate::planned_calls::TITLE_FIELD;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn planned_call(&mut self, message: PlannedCallMsg) -> Task<Message> {
        match message {
            PlannedCallMsg::Open => {
                self.gui.planned_calls.open(self.core.send_choices());
                return iced::widget::operation::focus(TITLE_FIELD);
            }
            PlannedCallMsg::Title(title) => self.gui.planned_calls.set_title(title),
            PlannedCallMsg::Time(typed) => self.gui.planned_calls.set_time(typed),
            PlannedCallMsg::Pick(choice) => self.gui.planned_calls.pick(choice),
            PlannedCallMsg::Length(minutes) => self.gui.planned_calls.set_length(minutes),
            PlannedCallMsg::Send => return self.send_plan(),
            PlannedCallMsg::Sent(sent) => {
                self.gui.planned_calls.sent(sent);
                self.drain();
                self.refresh();
            }
            PlannedCallMsg::Close => self.gui.planned_calls.close(),
            PlannedCallMsg::Answer { event, answer } => return self.answer_plan(&event, answer),
        }
        Task::none()
    }

    fn send_plan(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(plan) = self.gui.planned_calls.take_plan() else {
            return Task::none();
        };
        match self.core.plan_call(session, &plan) {
            Ok(sending) => {
                tracing::info!(minutes = plan.minutes, "planning a call");
                Task::perform(sending, |sent| {
                    Message::PlannedCall(PlannedCallMsg::Sent(sent))
                })
            }
            Err(why) => {
                self.gui.planned_calls.sent(Err(why));
                Task::none()
            }
        }
    }

    fn answer_plan(&mut self, event: &EventId, answer: Attendance) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(answering) = self.core.answer_planned_call(session, event, answer) else {
            return Task::none();
        };
        self.notice = None;
        tracing::info!(%event, ?answer, "answering a planned call");
        Task::perform(answering, |result| Message::TimelineActed {
            failed: tr!("Your answer was not sent. The log has details."),
            result,
        })
    }
}
