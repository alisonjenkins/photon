//! Finding an account's homeserver from its server's name, and how one signs in there.

use matrix_sdk::Client;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::{
    AuthorizationServerMetadata, GrantType, Prompt,
};
use matrix_sdk::ruma::api::client::session::get_login_types::v3::LoginType;

use crate::proxy::client_builder;
use crate::{ClientError, Connection};

/// A homeserver that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a way in that a server has or not")]
pub struct FoundServer {
    /// Its address, which every sign-in takes.
    pub homeserver: String,
    /// It takes a username and password.
    pub password: bool,
    /// It has a sign-in page of its own, for the user's browser.
    pub sso: bool,
    /// That page can make a new account.
    pub sign_up: bool,
    /// It signs a device in with a QR code that a phone scans.
    pub phone: bool,
}

/// Why no homeserver was found.
#[derive(Debug, thiserror::Error)]
pub enum FindServerError {
    #[error("no homeserver answers for {server}")]
    NotFound {
        server: String,
        #[source]
        source: Box<matrix_sdk::ClientBuildError>,
    },
    /// The proxy cannot be used, so nothing was asked.
    #[error("setting up the connection")]
    Connection(#[source] Box<ClientError>),
    /// The server's name was looked up securely, and it named an address that is not.
    #[error("{server} names a homeserver without encryption")]
    NotSecure { server: String },
}

/// [`find_server_through`] the system's own connection settings.
///
/// # Errors
/// [`FindServerError`], as there.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn find_server(server: &str) -> Result<FoundServer, FindServerError> {
    find_server_through(&Connection::default(), server).await
}

/// Find the homeserver of `server`, a server name such as `example.org` or an address such as
/// `https://matrix.example.org`, and ask it how one signs in.
///
/// Every request is made over `connection`. Nothing is kept on this device.
///
/// A way to sign in that the homeserver does not answer about counts as not offered.
///
/// # Errors
/// [`FindServerError::NotFound`] when no homeserver answers, and [`FindServerError::NotSecure`]
/// when the one named would be sent the password in the clear.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "find_server", skip_all)]
pub async fn find_server_through(
    connection: &Connection,
    server: &str,
) -> Result<FoundServer, FindServerError> {
    let client = client_builder(connection)
        .map_err(|error| FindServerError::Connection(Box::new(error)))?
        .server_name_or_homeserver_url(server)
        .build()
        .await
        .map_err(|source| FindServerError::NotFound {
            server: server.to_owned(),
            source: Box::new(source),
        })?;
    let homeserver = client.homeserver();
    if homeserver.scheme() != "https" && !server.starts_with("http://") {
        return Err(FindServerError::NotSecure {
            server: server.to_owned(),
        });
    }
    let flows = match client.matrix_auth().get_login_types().await {
        Ok(answer) => answer.flows,
        Err(error) => {
            tracing::info!(%error, "the homeserver lists no sign-in types");
            Vec::new()
        }
    };
    let password = flows.iter().any(|flow| matches!(flow, LoginType::Password(_)));
    let older_page = flows.iter().any(|flow| matches!(flow, LoginType::Sso(_)));
    let page = client.oauth().server_metadata().await;
    if let Err(error) = &page {
        tracing::info!(%error, "the homeserver has no sign-in page");
    }
    let phone = page.as_ref().is_ok_and(signs_in_by_code) && keeps_a_code(&client).await;
    let found = FoundServer {
        homeserver: homeserver.to_string(),
        password,
        sso: page.is_ok() || older_page,
        sign_up: page.is_ok_and(|page| page.prompt_values_supported.contains(&Prompt::Create)),
        phone,
    };
    tracing::info!(
        password = found.password,
        sso = found.sso,
        sign_up = found.sign_up,
        phone = found.phone,
        "homeserver found"
    );
    Ok(found)
}

/// Whether the sign-in page lets a device in that has no browser of its own to open it in.
fn signs_in_by_code(page: &AuthorizationServerMetadata) -> bool {
    page.device_authorization_endpoint.is_some()
        && page.grant_types_supported.contains(&GrantType::DeviceCode)
}

/// Whether the homeserver keeps the QR code's session, over which the two devices talk.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn keeps_a_code(client: &Client) -> bool {
    match client.oauth().check_qr_login_support().await {
        Ok(support) => support.can_generate(),
        Err(error) => {
            tracing::info!(%error, "the homeserver does not say whether it keeps QR codes");
            false
        }
    }
}
