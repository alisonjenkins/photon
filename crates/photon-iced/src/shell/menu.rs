//! The small menus next to their buttons: opening them, and doing what a line says.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::menu::MenuMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn menu(&mut self, message: MenuMsg) -> Task<Message> {
        match message {
            MenuMsg::Close => self.gui.menu = None,
            MenuMsg::Open(menu) => self.gui.menu = Some(menu),
            MenuMsg::Pick(picked) => {
                self.gui.menu = None;
                return self.update(*picked);
            }
        }
        Task::none()
    }

    /// Close the open menu, a picture's too; whether one was open.
    pub(super) fn dismiss_menu(&mut self) -> bool {
        self.gui.menu.take().is_some() || self.gui.timeline_area().picture_menu.take().is_some()
    }
}
