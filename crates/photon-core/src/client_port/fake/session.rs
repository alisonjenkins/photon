//! Signing in and out, and the session's life.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_client::FoundServer;
use photon_client::PhoneStep;

use super::*;
use crate::client_port::SessionPort;
use crate::client_port::session::phone_failed;
use crate::places::OtherNews;
use crate::places::SavedAccount;

impl FakePort {
    /// Deliver `news` for `account`, which is not in use, with the next poll.
    pub fn deliver_other_news(&self, account: AccountId, news: photon_client::AccountNews) {
        self.other_news
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(OtherNews { account, news });
    }
}

impl SessionPort for FakePort {
    fn find_server(
        &self,
        server: String,
    ) -> BoxFuture<'static, Result<FoundServer, ClientPortError>> {
        self.log_request("find_server");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .find_server(&server)
                .await
                .map_err(|error| map_error("Finding your server", error))
        })
    }

    fn last_homeserver(&self) -> Option<String> {
        self.client.last_homeserver()
    }

    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.log_request("sign_in_password");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_in_with_password(&request.username, request.password.expose())
                .await
                .map(account)
                .map_err(|error| map_error("Signing in", error))
        })
    }

    fn sign_in_sso(
        &self,
        _request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.log_request("sign_in_sso");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_in_with_oauth()
                .await
                .map(account)
                .map_err(|error| map_error("Signing in with single sign-on", error))
        })
    }

    fn sign_in_with_phone(
        &self,
        _homeserver: String,
        steps: UnboundedSender<PhoneStep>,
        digits: UnboundedReceiver<u8>,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        self.log_request("sign_in_with_phone");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_in_with_phone(steps, digits)
                .await
                .map_err(|error| map_error("Signing in with a phone", error))?
                .map(account)
                .map_err(|error| phone_failed(&error))
        })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .restore()
                .await
                .map(account)
                .map_err(|error| map_error("Restoring the session", error))
        })
    }

    fn poll_sync_status(&self) -> Option<SyncStatus> {
        self.client.take_sync_status()
    }

    fn restart_sync(&self) -> BoxFuture<'static, ()> {
        let client = self.client.clone();
        Box::pin(async move {
            if let Err(error) = client.restart_sync().await {
                tracing::warn!(%error, "sync not restarted");
            }
        })
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("sign_out");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .sign_out()
                .await
                .map_err(|error| map_error("Signing out", error))
        })
    }

    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        if self.client.take_session_ended() {
            Some(Box::pin(async {}))
        } else {
            None
        }
    }

    fn keeps_several_accounts(&self) -> bool {
        true
    }

    fn saved_accounts(&self) -> Vec<SavedAccount> {
        let saved = self.client.saved_accounts().into_iter();
        saved
            .map(|(id, user_id, in_use)| SavedAccount {
                id: AccountId::new(id),
                user_id,
                in_use,
            })
            .collect()
    }

    fn choose_account(&self, next: AccountChoice) -> bool {
        self.client.choose_account(match next {
            AccountChoice::Saved(id) => Some(id.get()),
            AccountChoice::New => None,
        })
    }

    fn set_account_aside(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("set_account_aside");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .set_account_aside()
                .map_err(|error| map_error("Switching accounts", error))
        })
    }
    fn follow_other_accounts(&self) -> BoxFuture<'static, ()> {
        self.log_request("follow_other_accounts");
        Box::pin(async {})
    }

    fn leave_other_accounts(&self) -> BoxFuture<'static, ()> {
        self.log_request("leave_other_accounts");
        Box::pin(async {})
    }

    fn poll_other_account(&self) -> Option<OtherNews> {
        self.other_news
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }
}
