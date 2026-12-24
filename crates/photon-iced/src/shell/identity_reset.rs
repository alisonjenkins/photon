//! Resetting the account's identity: the card, the homeserver's page and the new key.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::encryption::RecoveryKey;
use photon_api::identity_reset::ResetAnswer;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;
use crate::encryption::EncryptionMsg;
use crate::identity_reset::IdentityResetMsg;
use crate::identity_reset::PASSWORD_FIELD;

impl<C: PhotonCore> Shell<C> {
    /// Something on the card that resets the identity, or a step of it that ended.
    pub(super) fn identity_reset(&mut self, message: IdentityResetMsg) -> Task<Message> {
        let task = match message {
            IdentityResetMsg::Ask => {
                self.core.ask_identity_reset();
                Task::none()
            }
            IdentityResetMsg::Password(typed) => {
                if let Some(typed) = typed.take() {
                    self.gui.identity_reset.set_password(typed);
                }
                Task::none()
            }
            IdentityResetMsg::Confirm => self.confirm_identity_reset(),
            IdentityResetMsg::Answered(answer) => {
                self.refresh();
                match answer.take() {
                    Some(ResetAnswer::Approve(page)) => self.approve_identity_reset(&page),
                    Some(ResetAnswer::NewKey(key)) => self.identity_was_reset(key),
                    Some(ResetAnswer::Shown) if self.gui.identity_reset.asks_password() => {
                        iced::widget::operation::focus(PASSWORD_FIELD)
                    }
                    Some(ResetAnswer::Shown) | None => Task::none(),
                }
            }
            IdentityResetMsg::Cancel => Task::perform(self.core.cancel_identity_reset(), |()| {
                Message::IdentityReset(IdentityResetMsg::Cancelled)
            }),
            IdentityResetMsg::Cancelled => Task::none(),
        };
        self.refresh();
        task
    }

    fn confirm_identity_reset(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let password = self.gui.identity_reset.take_password();
        self.core
            .confirm_identity_reset(session, password)
            .map_or_else(Task::none, |step| {
                Task::perform(step, |answer| {
                    Message::IdentityReset(IdentityResetMsg::Answered(Handoff::new(answer)))
                })
            })
    }

    /// Open the homeserver's page and wait for the user's yes there.
    fn approve_identity_reset(&mut self, page: &str) -> Task<Message> {
        let opened = (self.open_link)(page);
        if let Err(error) = &opened {
            tracing::warn!(%error, "approval page not opened");
        }
        self.gui.identity_reset.set_page_failed(opened.is_err());
        self.confirm_identity_reset()
    }

    /// Show the new recovery key on the encryption panel. It is the only copy.
    fn identity_was_reset(&mut self, key: RecoveryKey) -> Task<Message> {
        if !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        let refresh = self.gui.encryption_area().open();
        let shown = EncryptionMsg::SetUpFinished(Handoff::new(Some(key)));
        let _ = self.gui.encryption_area().update(shown);
        self.encryption_call(refresh)
    }
}
