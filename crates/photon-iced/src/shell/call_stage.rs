//! Changing who is heard on the stage of the call.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;
use photon_api::session::BoxFuture;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn set_stage(&mut self, on: bool) -> Task<Message> {
        let Some(call) = &self.joined else {
            return Task::none();
        };
        let changing = self.core.set_stage(call, on);
        self.stage_changing(changing)
    }

    pub(super) fn let_speak(&mut self, user: &UserId, on: bool) -> Task<Message> {
        let Some(call) = &self.joined else {
            return Task::none();
        };
        let changing = self.core.let_speak(call, user, on);
        self.stage_changing(changing)
    }

    fn stage_changing(&mut self, changing: BoxFuture<()>) -> Task<Message> {
        self.refresh();
        Task::perform(changing, |()| Message::CoreChanged)
    }
}
