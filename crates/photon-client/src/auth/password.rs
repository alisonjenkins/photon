//! Sign in with a username and password.

use std::fmt;
use std::time::Duration;

use photon_platform::SecretStore;
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use matrix_sdk::ruma::api::error::ErrorKind;
use tracing::Instrument;

use crate::auth::{discard_new_store, log_out_best_effort, new_store_passphrase, store_is_new};
use crate::error::PasswordSignInError;
use crate::Connection;
use crate::session::passphrase_text;
use crate::{
    AccountSession, AuthKind, CorrelationId, SessionMeta, SessionSecrets, SignedIn, StoreLocation,
};

/// How long a sign-in may take. A homeserver can ask for a wait of many minutes after too many
/// attempts, and the SDK sits that wait out in silence before it tries again.
const PATIENCE: Duration = Duration::from_secs(40);

/// What the user typed. `Debug` hides the password.
#[derive(Clone, Copy)]
pub struct PasswordCredentials<'a> {
    pub homeserver: &'a str,
    pub username: &'a str,
    pub password: &'a str,
}

impl fmt::Debug for PasswordCredentials<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordCredentials")
            .field("homeserver", &self.homeserver)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Sign in, keep the session's secrets in `secrets`, and open the local store at `store` under
/// a fresh random passphrase.
///
/// A failed attempt leaves nothing behind: a store directory it created is removed, and a
/// device that was logged in but could not be saved is logged out again (best effort).
///
/// # Errors
/// [`PasswordSignInError::Rejected`] when the homeserver refuses the username or password;
/// otherwise the variant naming the step that failed.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn sign_in_with_password(
    credentials: &PasswordCredentials<'_>,
    device_display_name: &str,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
) -> Result<SignedIn, PasswordSignInError> {
    // Boxed, because the whole sign-in is large for what awaits it to hold.
    Box::pin(sign_in_with_password_through(
        &Connection::default(),
        credentials,
        device_display_name,
        secrets,
        store,
    ))
    .await
}

/// [`sign_in_with_password`] with every request made over `connection`, now and for as long as the
/// client lives.
///
/// # Errors
/// As [`sign_in_with_password`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn sign_in_with_password_through(
    connection: &Connection,
    credentials: &PasswordCredentials<'_>,
    device_display_name: &str,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
) -> Result<SignedIn, PasswordSignInError> {
    let set_aside = crate::auth::SetAside::existing(store);
    let created_store = store_is_new(store);
    let session_id = CorrelationId::new();
    let result = sign_in(
        connection,
        credentials,
        device_display_name,
        secrets,
        store,
        session_id.clone(),
    )
    .instrument(tracing::info_span!(
        "sign_in_password",
        homeserver = credentials.homeserver,
        session_id = %session_id
    ))
    .await;
    if result.is_err() {
        if created_store {
            discard_new_store(store);
        }
        if let Some(set_aside) = set_aside {
            set_aside.put_back();
        }
    }
    result
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn sign_in(
    connection: &Connection,
    credentials: &PasswordCredentials<'_>,
    device_display_name: &str,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
    session_id: CorrelationId,
) -> Result<SignedIn, PasswordSignInError> {
    let homeserver = credentials.homeserver;
    let store_passphrase =
        new_store_passphrase().map_err(|source| PasswordSignInError::Passphrase { source })?;
    let client = crate::build_client_with_passphrase(
        homeserver,
        store,
        Some(&passphrase_text(&store_passphrase)),
        connection,
    )
    .await
    .map_err(|source| PasswordSignInError::Client {
        homeserver: homeserver.to_owned(),
        source: Box::new(source),
    })?;

    // No refresh token is requested: a refreshed token would have to be written back to the
    // secret store on every refresh, and nothing does that yet.
    let login = client
        .matrix_auth()
        .login_username(credentials.username, credentials.password)
        .initial_device_display_name(device_display_name)
        .send();
    let response = match within(PATIENCE, login).await {
        Some(Ok(response)) => response,
        Some(Err(source)) => return Err(login_failed(&client, homeserver, source).await),
        None => {
            return Err(PasswordSignInError::Slow {
                homeserver: homeserver.to_owned(),
                after: PATIENCE,
            });
        }
    };

    let session = AccountSession::new(
        SessionMeta {
            user_id: response.user_id.to_string(),
            device_id: response.device_id.to_string(),
            homeserver: homeserver.to_owned(),
            auth_kind: AuthKind::Password,
            oauth_client_id: None,
        },
        SessionSecrets {
            access_token: response.access_token,
            refresh_token: response.refresh_token,
            store_passphrase,
        },
    );
    tracing::info!(user_id = %session.meta.user_id, device_id = %session.meta.device_id, "signed in");

    if let Err(source) = session.save(secrets).await {
        log_out_best_effort(&client, "the new device stays on the account").await;
        drop(client);
        return Err(PasswordSignInError::Save {
            user_id: session.meta.user_id,
            source,
        });
    }
    Ok(SignedIn {
        session,
        client,
        session_id,
        missed_keys: crate::MissedKeys::default(),
        push_rules: crate::PushRules::default(),
    })
}

/// Name the reason the homeserver refused a login for, `source`.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn login_failed(
    client: &matrix_sdk::Client,
    homeserver: &str,
    source: matrix_sdk::Error,
) -> PasswordSignInError {
    let homeserver = homeserver.to_owned();
    match source.client_api_error_kind() {
        Some(ErrorKind::Forbidden) => PasswordSignInError::Rejected { homeserver, source },
        // Homeservers name a login type they don't have in different ways, so ask which they
        // do have.
        Some(ErrorKind::Unknown | ErrorKind::Unrecognized | ErrorKind::InvalidParam)
            if takes_no_password(client).await =>
        {
            PasswordSignInError::NotOffered { homeserver, source }
        }
        _ => PasswordSignInError::Login { homeserver, source },
    }
}

/// Whether the homeserver lists its ways to sign in and a password is not one of them.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn takes_no_password(client: &matrix_sdk::Client) -> bool {
    let types = within(Duration::from_secs(10), client.matrix_auth().get_login_types()).await;
    match types {
        Some(Ok(types)) => !types
            .flows
            .iter()
            .any(|flow| matches!(flow, LoginType::Password(_))),
        Some(Err(error)) => {
            tracing::warn!(%error, "the homeserver did not say how to sign in");
            false
        }
        None => false,
    }
}

/// What `work` ends with, or `None` when it takes longer than `limit`.
#[cfg(not(target_arch = "wasm32"))]
async fn within<F: Future>(limit: Duration, work: F) -> Option<F::Output> {
    tokio::time::timeout(limit, work).await.ok()
}

/// What `work` ends with. The SDK never tries a request again in the browser, so nothing waits.
#[cfg(target_arch = "wasm32")]
#[allow(
    clippy::future_not_send,
    reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
)]
async fn within<F: Future>(_: Duration, work: F) -> Option<F::Output> {
    Some(work.await)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_sign_in_that_never_ends_is_given_up() {
        assert_eq!(within(PATIENCE, std::future::pending::<()>()).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_sign_in_that_ends_in_time_is_kept() {
        let work = async {
            tokio::time::sleep(Duration::from_secs(39)).await;
            7
        };
        assert_eq!(within(PATIENCE, work).await, Some(7));
    }
}
