//! Splitting the call into breakout rooms, and moving between them.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;

use super::Held;
use super::Message;
use super::Shell;
use crate::breakout::BreakoutMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn breakout(&mut self, message: BreakoutMsg) -> Task<Message> {
        let split = self.gui.call_area().breakout.update(message);
        let Some(call) = &self.joined else {
            return Task::none();
        };
        let changing = match (message, split) {
            (_, Some(split)) => self.core.split_call(call, split.groups, split.minutes),
            (BreakoutMsg::End, _) => self.core.end_groups(call),
            (BreakoutMsg::Visit(group), _) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                self.core
                    .move_to_group(call, &session.user().user_id, group)
            }
            _ => return Task::none(),
        };
        self.refresh();
        Task::perform(changing, |()| Message::CoreChanged)
    }

    pub(super) fn move_to_group(&mut self, user: &UserId, group: Option<usize>) -> Task<Message> {
        let Some(call) = &self.joined else {
            return Task::none();
        };
        let changing = self.core.move_to_group(call, user, group);
        self.refresh();
        Task::perform(changing, |()| Message::CoreChanged)
    }
}
