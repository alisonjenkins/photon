//! The room switcher card and the room keys: opening the card on the core's rows, moving in
//! it, and opening the room it picks or the room a step away.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::navigation::RoomStep;

use super::Message;
use super::Shell;
use crate::switcher::SwitcherMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open the switcher on the core's rows, or move in it, or open the room it picks.
    pub(super) fn switcher(&mut self, message: SwitcherMsg) -> Task<Message> {
        if message == SwitcherMsg::Open {
            if !self.gui.switcher.is_open() {
                let listed = self.core.switcher();
                self.gui.switcher.open(listed);
            }
            return Task::none();
        }
        self.gui
            .switcher
            .update(message)
            .map_or_else(Task::none, |room| {
                tracing::info!("room switched");
                self.update(Message::OpenRoom(room))
            })
    }

    /// Open the room a step away from the open one, as a click on its row does.
    pub(super) fn step_room(&mut self, step: RoomStep) -> Task<Message> {
        self.core
            .step_room(step)
            .map_or_else(Task::none, |room| self.update(Message::OpenRoom(room)))
    }

    /// Take the core's switcher rows again while the card is open.
    pub(super) fn show_switcher(&mut self) {
        if self.gui.switcher.is_open() {
            let listed = self.core.switcher();
            self.gui.switcher.refresh(listed);
        }
    }
}
