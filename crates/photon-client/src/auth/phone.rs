//! Signing this device in with a QR code that a phone scans (MSC4108).
//!
//! It is [`crate::link_device`] seen from the new device: this one shows the code, the phone
//! shows two digits that the user types here, and the homeserver's page on the phone asks to
//! allow the sign-in. The phone then sends the account's keys, so this device starts out
//! verified.

use std::pin::pin;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::{FutureExt as _, StreamExt as _, select};
use matrix_sdk::Client;
use matrix_sdk::authentication::oauth::ClientRegistrationData;
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, DeviceAuthorizationOAuthError, DeviceCodeErrorResponseType,
    GeneratedQrProgress, LoginFailureReason, LoginProgress, QRCodeLoginError, SecureChannelError,
};
use matrix_sdk::authentication::oauth::registration::{
    ApplicationType, ClientMetadata, Localized, OAuthGrantType,
};
use matrix_sdk::ruma::serde::Raw;
use photon_platform::SecretStore;
use tracing::Instrument;
use url::Url;

use crate::auth::{log_out_best_effort, new_store_passphrase};
use crate::error::{ClientError, SessionSaveError};
use crate::session::passphrase_text;
use crate::{
    AccountSession, AuthKind, Connection, CorrelationId, SessionMeta, SessionSecrets, SignedIn,
    StoreLocation,
};

/// What the app tells the sign-in about itself.
#[derive(Debug, Clone, Copy)]
pub struct PhoneSignInRequest<'a> {
    /// The homeserver that keeps the code. The phone may name another one for the account.
    pub homeserver: &'a str,
    /// Shown to the user on the page that allows the sign-in.
    pub client_name: &'a str,
    /// A page about the app; the homeserver may show it there too.
    pub client_uri: &'a str,
}

/// How far the sign-in has come.
#[derive(Clone, PartialEq, Eq)]
pub enum PhoneStep {
    /// Show these bytes as a QR code.
    Code(Vec<u8>),
    /// The phone scanned the code and shows the digits to answer with.
    Scanned,
    /// The user allows this device on the phone. Its page may show this code, to compare.
    Allow(String),
    /// This device is signed in, and is being sent the account's keys.
    TakingKeys,
}

// The code and what the page shows both belong to a sign-in, so they stay out of logs.
impl std::fmt::Debug for PhoneStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Code(_) => "Code(..)",
            Self::Scanned => "Scanned",
            Self::Allow(_) => "Allow(..)",
            Self::TakingKeys => "TakingKeys",
        })
    }
}

/// Why a phone did not sign this device in.
#[derive(Debug, thiserror::Error)]
pub enum PhoneSignInError {
    #[error("drawing a random passphrase for the local store")]
    Passphrase(#[source] getrandom::Error),
    #[error("opening the client for {homeserver}")]
    Client {
        homeserver: String,
        #[source]
        source: Box<ClientError>,
    },
    #[error("{value} is not a valid client URI")]
    ClientUri {
        value: String,
        #[source]
        source: url::ParseError,
    },
    #[error("encoding the client registration")]
    Metadata(#[source] serde_json::Error),
    #[error("the homeserver does not sign devices in with a QR code")]
    NotOffered,
    #[error("the digits were not those the phone showed")]
    WrongDigits,
    #[error("the code or the sign-in expired")]
    Expired,
    #[error("the phone gave up, or the sign-in was not allowed")]
    Refused,
    #[error("the sign-in was given up")]
    Cancelled,
    /// Which message is left out: it can hold the account's keys.
    #[error("the phone sent a message that was not expected")]
    Unexpected,
    #[error("the phone did not sign this device in")]
    Failed(#[source] Box<QRCodeLoginError>),
    #[error("the sign-in left the client without a session")]
    NoSession,
    #[error("keeping the session of {user_id} in the secret store")]
    Save {
        user_id: String,
        #[source]
        source: SessionSaveError,
    },
}

impl From<QRCodeLoginError> for PhoneSignInError {
    fn from(error: QRCodeLoginError) -> Self {
        match error {
            QRCodeLoginError::SecureChannel(SecureChannelError::InvalidCheckCode) => {
                Self::WrongDigits
            }
            QRCodeLoginError::NotFound
            | QRCodeLoginError::LoginFailure {
                reason: LoginFailureReason::AuthorizationExpired,
                ..
            } => Self::Expired,
            QRCodeLoginError::LoginFailure {
                reason: LoginFailureReason::UserCancelled,
                ..
            } => Self::Refused,
            QRCodeLoginError::LoginFailure {
                reason: LoginFailureReason::UnsupportedProtocol,
                ..
            }
            | QRCodeLoginError::OAuth(
                DeviceAuthorizationOAuthError::NoDeviceAuthorizationEndpoint,
            ) => Self::NotOffered,
            QRCodeLoginError::UnexpectedMessage { .. } => Self::Unexpected,
            QRCodeLoginError::OAuth(error) => match error.as_request_token_error() {
                Some(DeviceCodeErrorResponseType::AccessDenied) => Self::Refused,
                Some(DeviceCodeErrorResponseType::ExpiredToken) => Self::Expired,
                _ => Self::Failed(Box::new(QRCodeLoginError::OAuth(error))),
            },
            other => Self::Failed(Box::new(other)),
        }
    }
}

/// Sign in with the help of a phone that has the account: send each step to `steps`, and take
/// the digits the phone shows from `digits`. Dropping the sender of `digits` gives up.
///
/// The session's secrets go to `secrets`, and the local store at `store` opens under a fresh
/// random passphrase. A failed attempt leaves nothing behind: a store directory it created is
/// removed, and a device that was already signed in is logged out again (best effort).
///
/// # Errors
/// [`PhoneSignInError`], naming what went wrong.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn sign_in_with_phone(
    request: &PhoneSignInRequest<'_>,
    steps: UnboundedSender<PhoneStep>,
    digits: UnboundedReceiver<u8>,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
) -> Result<SignedIn, PhoneSignInError> {
    sign_in_with_phone_through(&Connection::default(), request, steps, digits, secrets, store).await
}

/// [`sign_in_with_phone`] with every request of this device made over `connection`, those to a
/// homeserver that the phone names too.
///
/// # Errors
/// As [`sign_in_with_phone`].
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn sign_in_with_phone_through(
    connection: &Connection,
    request: &PhoneSignInRequest<'_>,
    steps: UnboundedSender<PhoneStep>,
    digits: UnboundedReceiver<u8>,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
) -> Result<SignedIn, PhoneSignInError> {
    let set_aside = crate::auth::SetAside::existing(store);
    let created_store = crate::auth::store_is_new(store);
    let session_id = CorrelationId::new();
    let result = attempt(connection, request, steps, digits, secrets, store, session_id.clone())
        .instrument(tracing::info_span!(
            "sign_in_phone",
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

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn attempt(
    connection: &Connection,
    request: &PhoneSignInRequest<'_>,
    steps: UnboundedSender<PhoneStep>,
    digits: UnboundedReceiver<u8>,
    secrets: &dyn SecretStore,
    store: &StoreLocation,
    session_id: CorrelationId,
) -> Result<SignedIn, PhoneSignInError> {
    let registration = registration(request)?;
    let store_passphrase = new_store_passphrase().map_err(PhoneSignInError::Passphrase)?;
    let client = crate::build_client_with_passphrase(
        request.homeserver,
        store,
        Some(&passphrase_text(&store_passphrase)),
        connection,
    )
    .await
    .map_err(|source| PhoneSignInError::Client {
        homeserver: request.homeserver.to_owned(),
        source: Box::new(source),
    })?;
    if let Err(error) = follow(&client, &registration, steps, digits).await {
        // It can fail, or be given up, after the homeserver signed this device in.
        if client.session_meta().is_some() {
            log_out_best_effort(&client, "the new device stays on the account").await;
        }
        return Err(error);
    }
    let full = client
        .oauth()
        .full_session()
        .ok_or(PhoneSignInError::NoSession)?;
    let session = AccountSession::new(
        SessionMeta {
            user_id: full.user.meta.user_id.to_string(),
            device_id: full.user.meta.device_id.to_string(),
            // The phone names the account's homeserver, which may not be the one asked.
            homeserver: client.homeserver().to_string(),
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
        return Err(PhoneSignInError::Save {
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

/// Who this client is, as it registers with the homeserver.
fn registration(
    request: &PhoneSignInRequest<'_>,
) -> Result<ClientRegistrationData, PhoneSignInError> {
    let client_uri =
        Url::parse(request.client_uri).map_err(|source| PhoneSignInError::ClientUri {
            value: request.client_uri.to_owned(),
            source,
        })?;
    let mut metadata = ClientMetadata::new(
        ApplicationType::Native,
        vec![OAuthGrantType::DeviceCode],
        Localized::new(client_uri, []),
    );
    metadata.client_name = Some(Localized::new(request.client_name.to_owned(), []));
    let metadata = Raw::new(&metadata).map_err(PhoneSignInError::Metadata)?;
    Ok(metadata.into())
}

/// Run the SDK's sign-in to its end, passing its steps and the user's digits along.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn follow(
    client: &Client,
    registration: &ClientRegistrationData,
    steps: UnboundedSender<PhoneStep>,
    mut digits: UnboundedReceiver<u8>,
) -> Result<(), PhoneSignInError> {
    let oauth = client.oauth();
    let login = oauth.login_with_qr_code(Some(registration)).generate();
    let mut progress = pin!(login.subscribe_to_progress().fuse());
    let mut login = pin!(login.into_future().fuse());
    let mut waiting = None;
    loop {
        select! {
            state = progress.next() => {
                if let Some(step) = state.and_then(|state| step(state, &mut waiting)) {
                    tracing::info!(?step, "a phone signs this device in");
                    // Nobody listens once the user gave up, which `digits` tells too.
                    let _ = steps.unbounded_send(step);
                }
            }
            typed = digits.next() => {
                let Some(typed) = typed else {
                    tracing::info!("the sign-in with a phone was given up");
                    return Err(PhoneSignInError::Cancelled);
                };
                if let Some(waiting) = waiting.take()
                    && let Err(error) = waiting.send(typed).await
                {
                    tracing::warn!(%error, "the digits were not taken");
                }
            }
            ended = login => return ended.map_err(PhoneSignInError::from),
        }
    }
}

/// Which step `state` is. What takes the digits is kept in `waiting`.
fn step(
    state: LoginProgress<GeneratedQrProgress>,
    waiting: &mut Option<CheckCodeSender>,
) -> Option<PhoneStep> {
    match state {
        LoginProgress::Starting | LoginProgress::Done => None,
        LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(code)) => {
            Some(PhoneStep::Code(code.to_bytes()))
        }
        LoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(digits)) => {
            *waiting = Some(digits);
            Some(PhoneStep::Scanned)
        }
        LoginProgress::WaitingForToken { user_code } => Some(PhoneStep::Allow(user_code)),
        LoginProgress::SyncingSecrets => Some(PhoneStep::TakingKeys),
    }
}
