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

use super::*;
use crate::client_port::SessionPort;
use crate::client_port::session::phone_failed;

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
            let credentials = PasswordCredentials {
                homeserver: &request.homeserver,
                username: &request.username,
                password: request.password.expose(),
            };
            let signed_in = sign_in_with_password_through(
                &connection,
                &credentials,
                &inner.config.device_name,
                &*inner.config.secrets,
                &inner.config.store,
            )
            .await
            .map_err(|error| over(&connection, &error, map_sign_in(&error)))?;
            // The password has done its job; zero it before the slower sync start.
            drop(request);
            inner.carry_over(&signed_in).await;
            inner.go_live(signed_in).await
        })
    }

    fn sign_in_sso(
        &self,
        request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let connection = inner.connection().await?;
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
                &*inner.config.secrets,
                &inner.config.store,
            )
            .await
            .map_err(|error| over(&connection, &error, map_sso(&error)))?;
            inner.carry_over(&signed_in).await;
            inner.go_live(signed_in).await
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
            let request = PhoneSignInRequest {
                homeserver: &homeserver,
                client_name: photon_types::product::DISPLAY_NAME,
                client_uri: CLIENT_URI,
            };
            let secrets = &*inner.config.secrets;
            let store = &inner.config.store;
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
            inner.carry_over(&signed_in).await;
            inner.go_live(signed_in).await
        })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let meta = saved_meta(inner.config.session_file.as_ref())?;
            let connection = inner.connection().await?;
            let signed_in = SignedIn::restore_through(
                &connection,
                meta,
                &*inner.config.secrets,
                &inner.config.store,
            )
            .await
            .map_err(|error| over(&connection, &error, map_restore(&error)))?;
            inner.go_live(signed_in).await
        })
    }

    fn poll_session_ended(&self) -> Option<BoxFuture<'static, ()>> {
        let live = {
            let mut guard = self.inner.live();
            guard.as_mut()?.watch.try_ended()?;
            guard.take()?
        };
        let inner = Arc::clone(&self.inner);
        Some(Box::pin(async move {
            let user_id = live.signed_in.session.meta.user_id.clone();
            // The tokens are dead, so the saved session could only fail the next launch the
            // same way; sign-in starts with a new device, which takes this one's room keys.
            if let Err(error) = end_live(&inner, live, Ending::EndedByServer).await {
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
        Box::pin(async move {
            if let Some(sync) = sync {
                sync.restart().await;
            }
        })
    }

    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let live = self.inner.live().take();
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let live = live.ok_or(ClientPortError::NotSignedIn)?;
            let user_id = live.signed_in.session.meta.user_id.clone();
            let result = end_live(&inner, live, Ending::SignOut).await;
            match &result {
                Ok(()) => tracing::info!(%user_id, "signed out"),
                Err(error) => {
                    tracing::warn!(%error, cause = ?std::error::Error::source(error), %user_id, "signed out, but not everything was cleared");
                }
            }
            result
        })
    }
}
