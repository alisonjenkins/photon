//! Picking several messages and copying them.

use iced::Task;
use photon_api::PhotonCore;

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
