//! [`AccountsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::accounts::AccountsApi;
use photon_api::accounts::AccountsVm;
use photon_api::accounts::SwitchRefused;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SessionState;
use photon_api::session::SignedIn;
use photon_api::session::SignedOut;
use tracing::Instrument;

use crate::Core;
use crate::client_port::SessionPort;
use crate::settings::sections::calls::holds_call;

impl<P: SessionPort + Clone + Send + Sync + 'static> AccountsApi for Core<P> {
    fn accounts(&self) -> &Observable<AccountsVm> {
        self.accounts.vm()
    }

    fn read_accounts(&self) {
        let can_add = self.port.keeps_several_accounts();
        self.accounts.show(self.port.saved_accounts(), can_add);
        self.account.accounts(can_add);
    }

    fn open_accounts(&self) {
        self.read_accounts();
        self.accounts.set_open(true);
    }

    fn close_accounts(&self) {
        self.accounts.set_open(false);
    }

    fn leave_account(
        &self,
        session: Session<SignedIn>,
        next: AccountChoice,
    ) -> Result<BoxFuture<Session<SignedOut>>, Session<SignedIn>> {
        if holds_call(&self.calls.vm().snapshot()) {
            self.accounts.refuse(SwitchRefused::InCall);
            return Err(session);
        }
        let status = self.playing.leave();
        self.let_go_of_account();
        self.accounts.set_open(false);
        // The next account is on its way: no form shows in between.
        self.session.show(SessionState::SigningIn, None);
        let rooms = Arc::clone(&self.rooms);
        let port = self.port.clone();
        Ok(Box::pin(
            async move {
                // The game or music the status tells of is this account's until it goes.
                if let Some(status) = status {
                    status.await;
                }
                if let Err(error) = port.set_account_aside().await {
                    tracing::warn!(%error, "the account in use was not set aside");
                }
                rooms.clear();
                if !port.choose_account(next) {
                    tracing::warn!(
                        ?next,
                        "there is no such account; going back to the last one"
                    );
                }
                session.left()
            }
            .instrument(tracing::info_span!("session.leave_account")),
        ))
    }

    fn choose_account(&self, _session: &Session<SignedOut>, account: AccountId) -> bool {
        self.port.choose_account(AccountChoice::Saved(account))
    }
}
