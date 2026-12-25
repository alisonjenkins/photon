//! The older browser sign-in, `m.login.sso`: the homeserver's page redirects back with a token
//! that signs in once.

use std::fmt::Write as _;

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;
use url::Url;

use super::flow::{NewSession, Page};
use crate::auth::new_store_passphrase;
use crate::error::OAuthSignInError;
use crate::{AuthKind, SessionMeta};

/// Whether the homeserver lists this way to sign in.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub(super) async fn is_offered(client: &Client) -> bool {
    match client.matrix_auth().get_login_types().await {
        Ok(types) => types
            .flows
            .iter()
            .any(|flow| matches!(flow, LoginType::Sso(_))),
        Err(error) => {
            tracing::warn!(%error, "the homeserver did not say how to sign in");
            false
        }
    }
}

/// The homeserver's page, which redirects to `redirect_uri`.
///
/// The homeserver adds only its token to the address it is given, so that carries a secret of
/// this sign-in: without it, any web page could send a token and sign the user in to an account
/// that is not theirs.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub(super) async fn page(
    client: &Client,
    mut redirect_uri: Url,
    homeserver: &str,
) -> Result<Page, OAuthSignInError> {
    let state = secret()?;
    redirect_uri.query_pairs_mut().append_pair("state", &state);
    let url = client
        .matrix_auth()
        .get_sso_login_url(redirect_uri.as_str(), None)
        .await
        .map_err(|source| OAuthSignInError::Finish {
            homeserver: homeserver.to_owned(),
            source,
        })?;
    let url =
        Url::parse(&url).map_err(|source| OAuthSignInError::ClientUri { value: url, source })?;
    tracing::info!("the homeserver has the older browser sign-in only");
    Ok(Page { url, state })
}

fn secret() -> Result<String, OAuthSignInError> {
    let bytes = new_store_passphrase().map_err(|source| OAuthSignInError::Passphrase { source })?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// Sign in with the token in `redirect`, as a device called `device_name`.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub(super) async fn sign_in(
    client: &Client,
    redirect: &Url,
    device_name: &str,
    homeserver: &str,
) -> Result<NewSession, OAuthSignInError> {
    let token = redirect
        .query_pairs()
        .find_map(|(key, value)| (key == "loginToken").then_some(value))
        .ok_or_else(|| OAuthSignInError::NoLoginToken {
            homeserver: homeserver.to_owned(),
        })?;
    let answer = client
        .matrix_auth()
        .login_token(&token)
        .initial_device_display_name(device_name)
        .send()
        .await
        .map_err(|source| OAuthSignInError::Finish {
            homeserver: homeserver.to_owned(),
            source,
        })?;
    let meta = SessionMeta {
        user_id: answer.user_id.to_string(),
        device_id: answer.device_id.to_string(),
        homeserver: homeserver.to_owned(),
        auth_kind: AuthKind::Password,
        oauth_client_id: None,
    };
    Ok((meta, answer.access_token, answer.refresh_token))
}
