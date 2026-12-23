//! Going to a day in the open room.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::jump_date::DAY_FIELD;
use crate::jump_date::JumpDateMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn jump_date(&mut self, message: JumpDateMsg) -> Task<Message> {
        match message {
            JumpDateMsg::Open => {
                self.gui.jump_date.open();
                return iced::widget::operation::focus(DAY_FIELD);
            }
            JumpDateMsg::Typed(day) => self.gui.jump_date.set_typed(day),
            JumpDateMsg::Go(day) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let Some(room) = self.gui.open_room_id().cloned() else {
                    return Task::none();
                };
                let finding = self.core.find_day(session, &room, &day);
                self.gui.jump_date.finding();
                return Task::perform(finding, move |found| {
                    Message::JumpDate(JumpDateMsg::Found(room.clone(), found))
                });
            }
            JumpDateMsg::Found(room, found) => {
                // Closed, or in another room since: the user went on without it.
                if !self.gui.jump_date.waits() || self.gui.open_room_id() != Some(&room) {
                    return Task::none();
                }
                match found {
                    Ok(event) => {
                        self.gui.jump_date.close();
                        return self.show_message(room, &event);
                    }
                    Err(why) => self.gui.jump_date.failed(why),
                }
            }
            JumpDateMsg::Close => self.gui.jump_date.close(),
        }
        Task::none()
    }
}
