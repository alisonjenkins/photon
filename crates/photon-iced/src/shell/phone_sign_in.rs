//! Signing this window in with a phone.

use iced::Task;
use photon_api::PhotonCore;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;
use crate::phone_sign_in::DIGITS_FIELD;
use crate::phone_sign_in::PhoneSignInMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the card that signs this window in with a phone.
    pub(super) fn phone_sign_in(&mut self, message: PhoneSignInMsg) -> Task<Message> {
        let task = match message {
            PhoneSignInMsg::Start => self.start_phone_sign_in(),
            PhoneSignInMsg::Digits(typed) => {
                self.gui.sign_in_area().phone.set_digits(typed);
                Task::none()
            }
            PhoneSignInMsg::SendDigits => {
                let typed = self.gui.sign_in_area().phone.digits();
                if !self.core.send_phone_digits(typed) {
                    tracing::debug!("the digits were not two digits, or not asked for");
                }
                Task::none()
            }
        };
        self.refresh();
        task
    }

    /// Put the focus in the field for the digits once they are asked for.
    pub(super) fn follow_phone_sign_in(&mut self) -> Task<Message> {
        if self.gui.sign_in_area().phone.take_focus() {
            iced::widget::operation::focus(DIGITS_FIELD)
        } else {
            Task::none()
        }
    }

    /// Hand the homeserver to the core, under the same guard as any other sign-in.
    fn start_phone_sign_in(&mut self) -> Task<Message> {
        let session = match std::mem::replace(&mut self.session, Held::Lent) {
            Held::SignedOut(session) => session,
            held => {
                self.session = held;
                tracing::debug!("signing in with a phone ignored: a session is signed in or busy");
                return Task::none();
            }
        };
        let homeserver = self.gui.sign_in_area().address();
        tracing::info!("signing in with a phone");
        Task::perform(
            self.core.sign_in_with_phone(session, homeserver),
            |result| Message::SignInFinished(Handoff::new(result)),
        )
    }
}
