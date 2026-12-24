//! The homeserver's own web page for the account, where it has things done that Photon cannot
//! do: changing the password and email address, and closing the account.

use matrix_sdk::authentication::oauth::error::OAuthDiscoveryError;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::AccountManagementActionData;

use crate::SignedIn;

/// What the user wants to do on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPageFor {
    /// Change the password, the email address and other details.
    Details,
    /// Close the account for good.
    CloseAccount,
}

/// Why the homeserver's page is not known.
#[derive(Debug, thiserror::Error)]
#[error("asking the homeserver for its account page")]
pub struct ServerPageError(#[source] OAuthDiscoveryError);

/// The address of the homeserver's page for `what`; `None` when it has no such page.
///
/// # Errors
/// [`ServerPageError`] when the homeserver could not be asked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "server_page.find", skip(signed_in), fields(session_id = %signed_in.session_id))]
pub async fn server_page(
    signed_in: &SignedIn,
    what: ServerPageFor,
) -> Result<Option<String>, ServerPageError> {
    let action = match what {
        ServerPageFor::Details => AccountManagementActionData::Profile,
        ServerPageFor::CloseAccount => AccountManagementActionData::AccountDeactivate,
    };
    account_page(signed_in, action).await
}

/// The address of the homeserver's account page, opened at `action`; `None` when it has none.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn account_page(
    signed_in: &SignedIn,
    action: AccountManagementActionData<'_>,
) -> Result<Option<String>, ServerPageError> {
    match signed_in.client.oauth().cached_server_metadata().await {
        Ok(metadata) => {
            let page = metadata.account_management_url_with_action(action);
            tracing::info!(
                found = page.is_some(),
                "the homeserver was asked for its account page"
            );
            Ok(page
                // The page goes to the system's browser, so nothing but a web page will do.
                .filter(|page| matches!(page.scheme(), "https" | "http"))
                .map(Into::into))
        }
        // It signs people in by itself, without a separate account service.
        Err(OAuthDiscoveryError::NotSupported) => Ok(None),
        Err(error) => Err(ServerPageError(error)),
    }
}
