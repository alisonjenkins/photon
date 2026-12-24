//! Signing another device in with a QR code: the card's steps, and the page that allows it.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::link_device::DIGITS_FIELD;
use crate::link_device::LinkMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the card that links another device, or a linking that ended.
    pub(super) fn link_device(&mut self, message: LinkMsg) -> Task<Message> {
        let task = match message {
            LinkMsg::Start => self.start_link(),
            LinkMsg::Digits(typed) => {
                self.gui.link_device.set_digits(typed);
                Task::none()
            }
            LinkMsg::SendDigits => {
                if !self.core.send_link_digits(self.gui.link_device.digits()) {
                    tracing::debug!("the digits were not two digits, or not asked for");
                }
                Task::none()
            }
            LinkMsg::Allow => {
                self.allow_link();
                Task::none()
            }
            // The list of sessions, if it is open, has one more.
            LinkMsg::Ended => self.reread_sessions(),
            LinkMsg::Close => {
                self.core.close_link();
                Task::none()
            }
        };
        self.refresh();
        task
    }

    /// Put the focus in the field for the digits once they are asked for.
    pub(super) fn follow_link(&mut self) -> Task<Message> {
        if self.gui.link_device.take_focus() {
            iced::widget::operation::focus(DIGITS_FIELD)
        } else {
            Task::none()
        }
    }

    fn start_link(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("linking a device ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!("linking another device");
        Task::perform(self.core.start_link(session), |()| {
            Message::LinkDevice(LinkMsg::Ended)
        })
    }

    fn allow_link(&mut self) {
        let Some(page) = self.core.allow_link() else {
            return;
        };
        let opened = (self.open_link)(&page);
        if let Err(error) = &opened {
            tracing::warn!(%error, "the page that allows a new device was not opened");
        }
        self.refresh();
        self.gui.link_device.set_page_failed(opened.is_err());
    }
}
