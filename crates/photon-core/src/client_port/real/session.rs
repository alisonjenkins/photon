//! Signing in and out, and the session's life.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use photon_client::{
    FindServerError, FoundServer, PhoneSignInRequest, PhoneStep, find_server_through,
    sign_in_with_phone_through,
};

use photon_api::accounts::AccountChoice;

use super::*;
use crate::client_port::SessionPort;
use crate::client_port::session::phone_failed;
use crate::places::OtherNews;
use crate::places::SavedAccount;

impl SessionPort for RealPort {
    fn find_server(
        &self,
        server: String,
    ) -> BoxFuture<'static, Result<FoundServer, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let connection = inner.connection().await?;
            find_server_through(&connection, &server)
                .await
                .map_err(|error| match error {
                    FindServerError::NotSecure { .. } => ClientPortError::HomeserverNotSecure,
                    FindServerError::NotFound { .. } | FindServerError::Connection(_) => {
                        let source = cause(&error);
                        let homeserver = server;
                        over(
                            &connection,
                            &error,
                            ClientPortError::Homeserver { homeserver, source },
                        )
                    }
                })
        })
    }

    fn last_homeserver(&self) -> Option<String> {
        let file = self.inner.config.session_file.as_ref()?;
        file.last_homeserver()
    }

    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let connection = inner.connection().await?;
            let place = inner.places.current();
            let credentials = PasswordCredentials {
                homeserver: &request.homeserver,
                username: &request.username,
                password: request.password.expose(),
            };
            let signed_in = sign_in_with_password_through(
                &connection,
                &credentials,
                &inner.config.device_name,
                &*place.secrets,
                &place.store,
            )
            .await
            .map_err(|error| over(&connection, &error, map_sign_in(&error)))?;
            // The password has done its job; zero it before the slower sync start.
            drop(request);
            inner.carry_over(&signed_in, &place).await;
            inner.go_live(signed_in, place).await
        })
    }

    fn sign_in_sso(
        &self,
        request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let connection = inner.connection().await?;
            let place = inner.places.current();
            let oauth = OAuthSignInRequest {
                homeserver: &request.homeserver,
                client_name: photon_types::product::DISPLAY_NAME,
                client_uri: CLIENT_URI,
                timeout: SSO_TIMEOUT,
                create_account: request.create_account,
            };
            let signed_in = sign_in_with_oauth_through(
                &connection,
                &oauth,
                |url| crate::runtime::open_in_browser(url.as_str()).map_err(Into::into),
                &*place.secrets,
                &place.store,
            )
            .await
            .map_err(|error| over(&connection, &error, map_sso(&error)))?;
            inner.carry_over(&signed_in, &place).await;
            inner.go_live(signed_in, place).await
        })
    }

    fn sign_in_with_phone(
        &self,
        homeserver: String,
        steps: UnboundedSender<PhoneStep>,
        digits: UnboundedReceiver<u8>,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let connection = inner.connection().await?;
            let place = inner.places.current();
            let request = PhoneSignInRequest {
                homeserver: &homeserver,
                client_name: photon_types::product::DISPLAY_NAME,
                client_uri: CLIENT_URI,
            };
            let secrets = &*place.secrets;
            let store = &place.store;
            let signed_in =
                sign_in_with_phone_through(&connection, &request, steps, digits, secrets, store)
                    .await
                    .map_err(|error| {
                        let refusal = error.refusal();
                        let failed = refusal.map_or_else(
                            || phone_failed(&error),
                            |_| not_signed_in(&homeserver, refusal, &error),
                        );
                        over(&connection, &error, failed)
                    })?;
            inner.carry_over(&signed_in, &place).await;
            inner.go_live(signed_in, place).await
        })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let _opening = inner.opening.lock().await;
            let place = inner.places.current();
            if let Some(account) = inner.take_set_aside(place.id) {
                tracing::info!(account = place.id.get(), "back to an account that was set aside");
                if let Some(following) = account.following {
                    following.sync.stop().await;
                }
                return inner.sync(account.signed_in, account.watch, place).await;
            }
            let meta = saved_meta(place.session_file.as_ref())?;
            let connection = inner.connection().await?;
            let signed_in = SignedIn::restore_through(
                &connection,
                meta,
                &*place.secrets,
                &place.store,
            )
            .await
            .map_err(|error| over(&connection, &error, map_restore(&error)))?;
            inner.go_live(signed_in, place).await
        })
    }

    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        let live = {
            let mut guard = self.inner.live();
            guard.as_mut()?.watch.try_ended()?;
            guard.take()?
        };
        Some(Box::pin(async move {
            let user_id = live.signed_in.session.meta.user_id.clone();
            // The tokens are dead, so the saved session could only fail the next launch the
            // same way; sign-in starts with a new device, which takes this one's room keys.
            if let Err(error) = end_live(live, Ending::EndedByServer).await {
                tracing::warn!(%error, cause = ?std::error::Error::source(&error), %user_id, "ended session not fully cleared");
            }
        }))
    }

    fn poll_sync_status(&self) -> Option<SyncStatus> {
        let mut guard = self.inner.live();
        let receiver = &mut guard.as_mut()?.sync_status;
        // A closed channel means sync is gone with the session; nothing more to report.
        if !receiver.has_changed().unwrap_or(false) {
            return None;
        }
        let status = receiver.borrow_and_update().clone();
        drop(guard);
        Some(status)
    }

    fn restart_sync(&self) -> BoxFuture<'static, ()> {
        let sync = self
            .inner
            .live()
            .as_ref()
            .map(|live| Arc::clone(&live.sync));
        let syncs = sync.into_iter().chain(self.inner.other_syncs());
        let syncs: Vec<_> = syncs.collect();
        Box::pin(async move {
            for sync in syncs {
                sync.restart().await;
            }
        })
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let live = self.inner.live().take();
        Box::pin(async move {
            let live = live.ok_or(ClientPortError::NotSignedIn)?;
            let user_id = live.signed_in.session.meta.user_id.clone();
            let result = end_live(live, Ending::SignOut).await;
            match &result {
                Ok(()) => tracing::info!(%user_id, "signed out"),
                Err(error) => {
                    tracing::warn!(%error, cause = ?std::error::Error::source(error), %user_id, "signed out, but not everything was cleared");
                }
            }
            result
        })
    }

    fn keeps_several_accounts(&self) -> bool {
        self.inner.places.keeps_several()
    }

    fn saved_accounts(&self) -> Vec<SavedAccount> {
        self.inner.places.saved()
    }

    fn choose_account(&self, next: AccountChoice) -> bool {
        // The place of a live account is the one its searches and its sign-out use.
        self.inner.live().is_none() && self.inner.places.choose(next)
    }

    fn set_account_aside(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let live = self.inner.live().take();
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let live = live.ok_or(ClientPortError::NotSignedIn)?;
            #[cfg(not(target_arch = "wasm32"))]
            let runtime = live.runtime.clone();
            let (signed_in, watch, place) = stop_live(live).await;
            tracing::info!(account = place.id.get(), "set the account in use aside");
            let account = SetAside {
                following: None,
                signed_in,
                watch,
                #[cfg(not(target_arch = "wasm32"))]
                runtime,
            };
            inner.set_aside().insert(place.id, account);
            Ok(())
        })
    }

    fn follow_other_accounts(&self) -> BoxFuture<'static, ()> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            for place in inner.places.others() {
                let _opening = inner.opening.lock().await;
                // Another account may have been picked since the list was made.
                if inner.places.current().id == place.id {
                    continue;
                }
                let account = place.id.get();
                match inner.follow(place).await {
                    Ok(()) => tracing::info!(account, "following an account that is not in use"),
                    Err(error) => {
                        tracing::warn!(%error, account, "an account not in use is not followed");
                    }
                }
            }
        })
    }

    fn leave_other_accounts(&self) -> BoxFuture<'static, ()> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let _opening = inner.opening.lock().await;
            let syncs = inner.other_syncs();
            for account in inner.set_aside().values_mut() {
                account.following = None;
            }
            for sync in syncs {
                sync.stop().await;
            }
        })
    }

    fn poll_other_account(&self) -> Option<OtherNews> {
        let mut set_aside = self.inner.set_aside();
        set_aside.iter_mut().find_map(|(id, account)| {
            Some(OtherNews {
                account: *id,
                news: account.following.as_mut()?.news.try_next()?,
            })
        })
    }
}
