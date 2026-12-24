//! Reporting a message to the homeserver.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::report::REASON_FIELD;
use crate::report::ReportMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn report(&mut self, message: ReportMsg) -> Task<Message> {
        match message {
            ReportMsg::Open(event) => {
                self.gui.timeline_area().close_actions();
                self.gui.report.set_reason(String::new());
                let opened = self.core.open_report(&event);
                self.refresh();
                if opened {
                    return iced::widget::operation::focus(REASON_FIELD);
                }
            }
            ReportMsg::Reason(reason) => self.gui.report.set_reason(reason),
            ReportMsg::Send => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let sending = self.core.send_report(session, self.gui.report.reason());
                self.refresh();
                if let Some(sending) = sending {
                    return Task::perform(sending, |()| Message::Report(ReportMsg::Ended));
                }
            }
            ReportMsg::Ended => {
                self.drain();
                self.refresh();
            }
            ReportMsg::Close => {
                self.core.close_report();
                self.refresh();
            }
        }
        Task::none()
    }
}
