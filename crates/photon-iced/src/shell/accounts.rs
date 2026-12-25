//! Using another account that is signed in on this device, or signing in to one more.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::session::Session;
use photon_api::session::SignedOut;
use photon_api::RoomId;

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
            AccountsMsg::Add => {
                self.gui.accounts.go_to(None);
                self.leave_after_drafts(AccountChoice::New)
            }
            AccountsMsg::Leave(next) => self.leave_account(next),
            AccountsMsg::Left(session) => session.take().map_or_else(Task::none, |session| {
                tracing::info!("the last account is set aside; restoring the next");
                self.bring_back_account(session)
            }),
        };
        self.refresh();
        task
    }

    /// Hear what is new for the accounts that are not in use.
    pub(super) fn poll_other_accounts(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .poll_other_accounts(session)
            .map_or_else(Task::none, |work| Task::perform(work, |()| Message::Done))
    }

    /// Open the `room` that a clicked notice was about, with `account`, whose room it is.
    pub(super) fn open_with(&mut self, account: AccountId, room: RoomId) -> Task<Message> {
        if self.gui.accounts.uses(account) {
            return self.open_room(room);
        }
        tracing::info!(account = account.get(), "a notice was clicked; using its account");
        // When a call keeps the account in use, the card says so.
        self.core.open_accounts();
        let using = self.accounts(AccountsMsg::Use(account));
        self.gui.accounts.go_to(Some(room));
        using
    }

    fn use_account(&mut self, account: AccountId) -> Task<Message> {
        self.gui.accounts.go_to(None);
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
                Ok(leaving) => {
                    let leaving = Task::perform(leaving, |session| {
                        Message::Accounts(AccountsMsg::Left(Handoff::new(session)))
                    });
                    if next == AccountChoice::New {
                        self.gui.sign_in_area().ask_for_another();
                    }
                    Task::batch([self.put_room_away(), leaving])
                }
                Err(session) => {
                    tracing::info!("still using the same account");
                    self.gui.accounts.go_to(None);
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

    /// The account in use leaves the screen: its open room, what stood beside it, and the
    /// settings, which would cover the sign-in form.
    pub(super) fn put_room_away(&mut self) -> Task<Message> {
        let side = self.close_side();
        self.gui.open_room = None;
        self.gui.composer.close();
        self.gui.emoji.close();
        self.gui.settings_area().close();
        self.going_to = None;
        side
    }

    fn bring_back_account(&self, session: Session<SignedOut>) -> Task<Message> {
        Task::perform(self.core.restore(session), |slot| {
            Message::Restored(Handoff::new(slot))
        })
    }
}
