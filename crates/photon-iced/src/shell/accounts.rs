//! Using another account that is signed in on this device, or signing in to one more.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::session::Session;
use photon_api::session::SignedOut;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;
use crate::accounts::AccountsMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn accounts(&mut self, message: AccountsMsg) -> Task<Message> {
        let task = match message {
            AccountsMsg::Open => {
                self.core.open_accounts();
                Task::none()
            }
            AccountsMsg::Close => {
                self.core.close_accounts();
                Task::none()
            }
            AccountsMsg::Use(account) => self.use_account(account),
            AccountsMsg::Add => self.leave_after_drafts(AccountChoice::New),
            AccountsMsg::Leave(next) => self.leave_account(next),
            AccountsMsg::Left(session) => session.take().map_or_else(Task::none, |session| {
                tracing::info!("the last account is set aside; restoring the next");
                self.bring_back_account(session)
            }),
        };
        self.refresh();
        task
    }

    fn use_account(&mut self, account: AccountId) -> Task<Message> {
        match std::mem::replace(&mut self.session, Held::Lent) {
            Held::SignedOut(session) if self.core.choose_account(&session, account) => {
                self.bring_back_account(session)
            }
            held => {
                self.session = held;
                self.leave_after_drafts(AccountChoice::Saved(account))
            }
        }
    }

    /// The account in use keeps what is being written, then makes way for `next`.
    fn leave_after_drafts(&mut self, next: AccountChoice) -> Task<Message> {
        self.drafts_changed = false;
        let leave = Task::done(Message::Accounts(AccountsMsg::Leave(next)));
        self.keep_drafts().chain(leave)
    }

    fn leave_account(&mut self, next: AccountChoice) -> Task<Message> {
        match std::mem::replace(&mut self.session, Held::Lent) {
            Held::SignedIn(session) => match self.core.leave_account(session, next) {
                Ok(leaving) => Task::perform(leaving, |session| {
                    Message::Accounts(AccountsMsg::Left(Handoff::new(session)))
                }),
                Err(session) => {
                    tracing::info!("still using the same account");
                    self.session = Held::SignedIn(session);
                    Task::none()
                }
            },
            held => {
                tracing::debug!("switching accounts ignored: nobody is signed in");
                self.session = held;
                Task::none()
            }
        }
    }

    fn bring_back_account(&self, session: Session<SignedOut>) -> Task<Message> {
        Task::perform(self.core.restore(session), |slot| {
            Message::Restored(Handoff::new(slot))
        })
    }
}
