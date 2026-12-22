//! The device check before a call: what a press on its card asks.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::device_check::DeviceCheckMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn device_check(&mut self, message: DeviceCheckMsg) -> Task<Message> {
        match message {
            DeviceCheckMsg::Cancel => self.core.close_device_check(),
            DeviceCheckMsg::Choose(kind, device) => self.core.choose_checked_device(kind, device),
            DeviceCheckMsg::Join(room) => return self.join_call_in(room),
            DeviceCheckMsg::JoinAndSkip(room) => {
                self.core.skip_device_check(true);
                return self.join_call_in(room);
            }
            DeviceCheckMsg::Turn(kind, on) => self.core.turn_checked_device(kind, on),
        }
        self.refresh();
        Task::none()
    }
}
