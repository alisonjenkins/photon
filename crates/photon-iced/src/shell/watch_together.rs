//! Watching a video of the chat together with the call.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::watch_together::TogetherMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn together(&mut self, message: TogetherMsg) -> Task<Message> {
        if let Some(call) = &self.joined {
            match message {
                TogetherMsg::Show(event) => self.core.show_to_call(call, &event),
                TogetherMsg::Watch(on) => self.core.watch_together(call, on),
            }
        } else {
            tracing::debug!("nothing is shown to a call: none is up");
        }
        self.refresh();
        Task::none()
    }
}
