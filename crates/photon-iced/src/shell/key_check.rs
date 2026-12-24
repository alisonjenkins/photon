//! Checking the recovery key from the encryption panel, and the line that asks for it.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::key_check::KEY_FIELD;
use crate::key_check::KeyCheckMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn key_check(&mut self, message: KeyCheckMsg) -> Task<Message> {
        let task = match message {
            KeyCheckMsg::Ask => {
                self.core.clear_key_check();
                let opened = if self.gui.encryption_area().is_open() {
                    None
                } else {
                    self.gui.encryption_area().open()
                };
                self.gui.key_check.ask();
                Task::batch([
                    self.encryption_call(opened),
                    iced::widget::operation::focus(KEY_FIELD),
                ])
            }
            KeyCheckMsg::Typed(typed) => {
                if let Some(typed) = typed.take() {
                    self.gui.key_check.set_typed(typed);
                }
                Task::none()
            }
            KeyCheckMsg::Check => self.check_recovery_key(),
            KeyCheckMsg::Ended => {
                // The answer stays on screen. After any but "right", so does the form.
                let result = self.core.key_check().snapshot().result;
                if result == Some(photon_api::key_check::KeyCheckResult::Right) {
                    self.gui.key_check.close();
                }
                Task::none()
            }
            KeyCheckMsg::Cancel => {
                self.close_key_check();
                Task::none()
            }
            KeyCheckMsg::PutOff(how) => {
                if let Held::SignedIn(session) = &self.session {
                    self.core.put_off_key_check(session, how);
                }
                Task::none()
            }
        };
        self.refresh();
        task
    }

    /// Close the form and wipe what was typed.
    pub(super) fn close_key_check(&mut self) {
        self.gui.key_check.close();
        self.core.clear_key_check();
    }

    fn check_recovery_key(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .check_recovery_key(session, self.gui.key_check.typed())
            .map_or_else(Task::none, |check| {
                Task::perform(check, |()| Message::KeyCheck(KeyCheckMsg::Ended))
            })
    }
}
