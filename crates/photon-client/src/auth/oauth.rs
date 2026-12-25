//! Sign in through OIDC (or SSO behind it).
//!
//! Natively the redirect comes back to a loopback listener, and the app supplies the step this
//! crate cannot do: opening the authorization URL in the user's browser. In the browser build
//! the authorization page opens in a pop-up window, and the homeserver redirects it to
//! `sso-callback.html` beside the app's page, which posts its address back
//! ([`crate::auth::page_redirect`]). Either way the rest happens here: registering the client,
//! waiting for the redirect, and exchanging the code.

use std::time::Duration;

use photon_platform::SecretStore;
use url::Url;

use crate::Connection;
use crate::error::{OAuthSignInError, OpenBrowserError};
use crate::{SignedIn, StoreLocation};

/// What the app tells the sign-in about itself and how long to wait for the user.
#[derive(Debug, Clone, Copy)]
pub struct OAuthSignInRequest<'a> {
    pub homeserver: &'a str,
    /// Shown to the user on the consent page.
    pub client_name: &'a str,
    /// A page about the app; the homeserver may show it on the consent page.
    pub client_uri: &'a str,
    /// How long to wait for the redirect after the browser was opened.
    pub timeout: Duration,
    /// Open the homeserver's page to make a new account, rather than to sign in to one.
    pub create_account: bool,
}

/// Sign in, keep the session's secrets in `secrets`, and open the local store at `store` under
/// a fresh random passphrase.
///
/// `open_browser` is called once with the authorization URL; it must open it in the user's
/// browser and return without waiting for the user. The redirect comes back to a listener on
/// 127.0.0.1 that lives until this future finishes.
///
/// A failed attempt leaves nothing behind: a store directory it created is removed, and a
/// device that was signed in but could not be saved is logged out again (best effort).
///
/// In the browser build `open_browser` is not called: the page opens the authorization URL in
/// a pop-up itself, and the redirect comes back from it. `request.client_uri` is not used there
/// either, as a web client's home page must be on the redirect's host: the app's own page
/// folder is registered instead.
///
/// # Errors
/// [`OAuthSignInError`], naming the step that failed.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn sign_in_with_oauth<F>(
    request: &OAuthSignInRequest<'_>,
    open_browser: F,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
) -> Result<SignedIn, OAuthSignInError>
where
    F: FnOnce(Url) -> Result<(), OpenBrowserError>,
{
    sign_in_with_oauth_through(&Connection::default(), request, open_browser, secrets, store).await
}

/// [`sign_in_with_oauth`] with every request of this app made over `connection`. The page
/// `open_browser` shows follows the browser's own settings.
///
/// # Errors
/// As [`sign_in_with_oauth`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn sign_in_with_oauth_through<F>(
    connection: &Connection,
    request: &OAuthSignInRequest<'_>,
    open_browser: F,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
) -> Result<SignedIn, OAuthSignInError>
where
    F: FnOnce(Url) -> Result<(), OpenBrowserError>,
{
    use tracing::Instrument;

    let set_aside = crate::auth::SetAside::existing(store);
    let created_store = crate::auth::store_is_new(store);
    let session_id = crate::CorrelationId::new();
    #[cfg(not(target_arch = "wasm32"))]
    let attempt = native::sign_in(
        connection,
        request,
        open_browser,
        secrets,
        store,
        session_id.clone(),
    );
    #[cfg(target_arch = "wasm32")]
    let attempt = {
        drop(open_browser);
        browser::sign_in(connection, request, secrets, store, session_id.clone())
    };
    let result = attempt
        .instrument(tracing::info_span!(
            "sign_in_oauth",
            homeserver = request.homeserver,
            session_id = %session_id
        ))
        .await;
    if result.is_err() {
        if created_store {
            crate::auth::discard_new_store(store);
        }
        if let Some(set_aside) = set_aside {
            set_aside.put_back();
        }
    }
    result
}

/// The steps both targets share: registering this client, and turning the redirect into a
/// saved session.
mod flow {
    use photon_platform::SecretStore;
    use matrix_sdk::Client;
    use matrix_sdk::authentication::oauth::OAuthAuthorizationData;
    use matrix_sdk::authentication::oauth::registration::{
        ApplicationType, ClientMetadata, Localized, OAuthGrantType,
    };
    use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::Prompt;
    use matrix_sdk::ruma::serde::Raw;
    use url::Url;

    use crate::Connection;
    use crate::auth::{log_out_best_effort, new_store_passphrase};
    use crate::error::OAuthSignInError;
    use crate::session::passphrase_text;
    use crate::{
        AccountSession, AuthKind, CorrelationId, SessionMeta, SessionSecrets, SignedIn,
        StoreLocation,
    };

    /// A sign-in waiting for its redirect.
    pub(super) struct Pending {
        pub client: Client,
        pub authorization: OAuthAuthorizationData,
        store_passphrase: Vec<u8>,
    }

    /// Who this client is, as it registers with the homeserver.
    pub(super) struct Registration<'a> {
        pub homeserver: &'a str,
        pub kind: ApplicationType,
        pub redirect_uri: Url,
        pub client_uri: Url,
        pub client_name: &'a str,
        pub create_account: bool,
    }

    /// Open the client over a fresh store passphrase, register it for `registration`'s
    /// redirect, and prepare the authorization URL.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
        )
    )]
    pub(super) async fn start(
        connection: &Connection,
        registration: Registration<'_>,
        store: &StoreLocation,
    ) -> Result<Pending, OAuthSignInError> {
        let homeserver = registration.homeserver;
        let store_passphrase =
            new_store_passphrase().map_err(|source| OAuthSignInError::Passphrase { source })?;
        let client = crate::build_client_with_passphrase(
            homeserver,
            store,
            Some(&passphrase_text(&store_passphrase)),
            connection,
        )
        .await
        .map_err(|source| OAuthSignInError::Client {
            homeserver: homeserver.to_owned(),
            source: Box::new(source),
        })?;

        // Each sign-in registers its own client: the native redirect's port is only known now.
        let mut metadata = ClientMetadata::new(
            registration.kind,
            vec![OAuthGrantType::AuthorizationCode {
                redirect_uris: vec![registration.redirect_uri.clone()],
            }],
            Localized::new(registration.client_uri, []),
        );
        metadata.client_name = Some(Localized::new(registration.client_name.to_owned(), []));
        let metadata =
            Raw::new(&metadata).map_err(|source| OAuthSignInError::Metadata { source })?;

        let login = client
            .oauth()
            .login(registration.redirect_uri, None, Some(metadata.into()), None);
        let login = if registration.create_account {
            login.prompt(vec![Prompt::Create])
        } else {
            login
        };
        let authorization = login
            .build()
            .await
            .map_err(|source| OAuthSignInError::Authorize {
                homeserver: homeserver.to_owned(),
                source,
            })?;
        Ok(Pending {
            client,
            authorization,
            store_passphrase,
        })
    }

    /// Exchange the code in `redirect` and save the session in `secrets`. A device that signed
    /// in but could not be saved is logged out again.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::future_not_send,
            reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
        )
    )]
    pub(super) async fn finish(
        pending: Pending,
        redirect: Result<Url, OAuthSignInError>,
        homeserver: &str,
        secrets: &dyn SecretStore,
        session_id: CorrelationId,
    ) -> Result<SignedIn, OAuthSignInError> {
        let Pending {
            client,
            authorization,
            store_passphrase,
        } = pending;
        let oauth = client.oauth();
        let redirect = match redirect {
            Ok(redirect) => redirect,
            Err(error) => {
                // Forget the pending authorization rather than leave it to a later redirect.
                oauth.abort_login(&authorization.state).await;
                return Err(error);
            }
        };

        oauth
            .finish_login(redirect.into())
            .await
            .map_err(|source| OAuthSignInError::Finish {
                homeserver: homeserver.to_owned(),
                source,
            })?;

        let full = oauth
            .full_session()
            .ok_or_else(|| OAuthSignInError::NoSession {
                homeserver: homeserver.to_owned(),
            })?;
        let session = AccountSession::new(
            SessionMeta {
                user_id: full.user.meta.user_id.to_string(),
                device_id: full.user.meta.device_id.to_string(),
                homeserver: homeserver.to_owned(),
                auth_kind: AuthKind::Oidc,
                oauth_client_id: Some(full.client_id.as_str().to_owned()),
            },
            SessionSecrets {
                access_token: full.user.tokens.access_token,
                refresh_token: full.user.tokens.refresh_token,
                store_passphrase,
            },
        );
        tracing::info!(user_id = %session.meta.user_id, device_id = %session.meta.device_id, "signed in");

        if let Err(source) = session.save(secrets).await {
            log_out_best_effort(&client, "the new device stays on the account").await;
            drop(client);
            return Err(OAuthSignInError::Save {
                user_id: session.meta.user_id,
                source,
            });
        }
        Ok(SignedIn {
            session,
            client,
            session_id,
            push_rules: crate::PushRules::default(),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use photon_platform::SecretStore;
    use matrix_sdk::authentication::oauth::registration::ApplicationType;
    use url::Url;

    use super::OAuthSignInRequest;
    use super::flow::{self, Registration};
    use crate::Connection;
    use crate::auth::loopback::Loopback;
    use crate::error::{OAuthSignInError, OpenBrowserError};
    use crate::{CorrelationId, SignedIn, StoreLocation};

    pub(super) async fn sign_in<F>(
        connection: &Connection,
        request: &OAuthSignInRequest<'_>,
        open_browser: F,
        secrets: &dyn SecretStore,
        store: &StoreLocation,
        session_id: CorrelationId,
    ) -> Result<SignedIn, OAuthSignInError>
    where
        F: FnOnce(Url) -> Result<(), OpenBrowserError>,
    {
        let client_uri =
            Url::parse(request.client_uri).map_err(|source| OAuthSignInError::ClientUri {
                value: request.client_uri.to_owned(),
                source,
            })?;
        let listener = Loopback::bind()
            .await
            .map_err(|source| OAuthSignInError::Listen { source })?;
        let pending = flow::start(
            connection,
            Registration {
                homeserver: request.homeserver,
                kind: ApplicationType::Native,
                redirect_uri: listener.redirect_uri(),
                client_uri,
                client_name: request.client_name,
                create_account: request.create_account,
            },
            store,
        )
        .await?;
        let redirect = wait_for_redirect(request, open_browser, listener, &pending.authorization).await;
        flow::finish(pending, redirect, request.homeserver, secrets, session_id).await
    }

    async fn wait_for_redirect<F>(
        request: &OAuthSignInRequest<'_>,
        open_browser: F,
        listener: Loopback,
        authorization: &matrix_sdk::authentication::oauth::OAuthAuthorizationData,
    ) -> Result<Url, OAuthSignInError>
    where
        F: FnOnce(Url) -> Result<(), OpenBrowserError>,
    {
        open_browser(authorization.url.clone())
            .map_err(|source| OAuthSignInError::OpenBrowser { source })?;
        match tokio::time::timeout(
            request.timeout,
            listener.accept_redirect(authorization.state.secret()),
        )
        .await
        {
            Err(_elapsed) => Err(OAuthSignInError::Timeout {
                after: request.timeout,
            }),
            Ok(Err(source)) => Err(OAuthSignInError::Redirect { source }),
            Ok(Ok(url)) => Ok(url),
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod browser;
