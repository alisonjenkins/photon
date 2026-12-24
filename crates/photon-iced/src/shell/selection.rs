//! Picking several messages, and copying or deleting them.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::delete_several::SomeNotDeleted;

use super::Held;
use super::Message;
use super::Shell;
use crate::selection::SelectionMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn selection(&mut self, message: SelectionMsg) -> Task<Message> {
        let timeline = self.gui.timeline_area();
        match message {
            SelectionMsg::Start(event) => {
                timeline.close_actions();
                timeline.selection.start(event);
            }
            SelectionMsg::Toggle(event) => timeline.selection.toggle(event),
            SelectionMsg::Reason(reason) => timeline.selection.because(reason),
            SelectionMsg::Keep => {
                let _ = timeline.selection.keep();
            }
            SelectionMsg::AskDelete if timeline.selection.picked().is_empty() => {}
            SelectionMsg::AskDelete => {
                let may = self.core.deletable(timeline.selection.picked()).len();
                timeline.selection.ask(may);
            }
            SelectionMsg::Delete => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let reason = timeline.selection.keep();
                let picked = timeline.selection.stop();
                tracing::info!(messages = picked.len(), "deleting messages");
                self.notice = None;
                let deleting = self.core.delete_several(session, &picked, &reason);
                return Task::perform(deleting, |result| {
                    Message::Selection(SelectionMsg::Deleted(result))
                });
            }
            SelectionMsg::Deleted(result) => {
                if result.is_err() {
                    self.notice = Some(SomeNotDeleted::TEXT);
                }
            }
            SelectionMsg::Stop => {
                let _ = timeline.selection.stop();
            }
            SelectionMsg::Copy => {
                let picked = timeline.selection.stop();
                if picked.is_empty() {
                    return Task::none();
                }
                tracing::info!(messages = picked.len(), "copying messages");
                return iced::clipboard::write(self.core.chat_log(&picked)).discard();
            }
        }
        Task::none()
    }
}
