//! Finding the homeserver to sign in to, before the sign-in form asks for anything else.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::sign_in::FindServerMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn find_server(&mut self, message: FindServerMsg) -> Task<Message> {
        match message {
            FindServerMsg::Submit => {
                let typed = self.gui.sign_in_area().typed_server();
                let search = self.core.find_server(&typed);
                self.refresh();
                search.map_or_else(Task::none, |search| {
                    Task::perform(search, |()| Message::FindServer(FindServerMsg::Answered))
                })
            }
            FindServerMsg::Answered => {
                self.refresh();
                let next = self.gui.sign_in_area().next_field();
                tracing::info!(password_sign_in = next.is_some(), "homeserver answered");
                next.map_or_else(Task::none, iced::widget::operation::focus)
            }
            FindServerMsg::Change => {
                self.core.forget_server();
                self.refresh();
                iced::widget::operation::focus(crate::sign_in::SERVER_FIELD)
            }
        }
    }
}
