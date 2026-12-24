//! Why a homeserver did not sign the user in, as far as it said.

use std::time::Duration;

use matrix_sdk::authentication::oauth::OAuthError;
use matrix_sdk::authentication::oauth::error::DeviceAuthorizationOAuthError;
use matrix_sdk::authentication::oauth::error::OAuthAuthorizationCodeError;
use matrix_sdk::authentication::oauth::error::OAuthClientRegistrationError;
use matrix_sdk::authentication::oauth::error::OAuthDiscoveryError;
use matrix_sdk::authentication::oauth::qrcode::{QRCodeLoginError, SecureChannelError};
use matrix_sdk::ruma::api::error::{ErrorKind, RetryAfter};
use matrix_sdk::ruma::time::SystemTime;
use matrix_sdk::{ClientBuildError, HttpError};

use crate::PhoneSignInError;
use crate::error::{ClientError, OAuthSignInError, PasswordSignInError};

/// Why a sign-in was refused, for the causes a user can do something about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SignInRefusal {
    /// The account was closed (deactivated).
    AccountClosed,
    /// An administrator locked the account.
    AccountLocked,
    /// The user chose not to sign in on the server's page.
    Declined,
    /// No connection to the server could be made, or it broke.
    NoConnection,
    /// The server takes no passwords.
    PasswordNotOffered,
    /// The server failed to serve the request.
    ServerTrouble,
    /// The server did not finish the sign-in in the time Photon waits for one.
    Slow,
    /// The server has no single sign-on that Photon can use.
    SsoNotOffered,
    /// There were too many attempts, and the server says how long to wait, if it does.
    TooManyAttempts { wait: Option<Duration> },
}

impl PasswordSignInError {
    /// Why the homeserver refused, or `None` when it is not known.
    #[must_use]
    pub fn refusal(&self) -> Option<SignInRefusal> {
        match self {
            Self::Client { source, .. } => of_client(source),
            Self::Login { source, .. } => of_sdk(source),
            Self::NotOffered { .. } => Some(SignInRefusal::PasswordNotOffered),
            Self::Slow { .. } => Some(SignInRefusal::Slow),
            Self::Passphrase { .. } | Self::Rejected { .. } | Self::Save { .. } => None,
        }
    }
}

impl OAuthSignInError {
    /// Why the homeserver refused, or `None` when it is not known.
    #[must_use]
    pub fn refusal(&self) -> Option<SignInRefusal> {
        match self {
            Self::Client { source, .. } => of_client(source),
            Self::Authorize { source, .. } => of_oauth(source),
            Self::Finish { source, .. } => of_sdk(source),
            _ => None,
        }
    }
}

impl PhoneSignInError {
    /// Why the homeserver refused, or `None` when it is not known or the error says it itself.
    #[must_use]
    pub fn refusal(&self) -> Option<SignInRefusal> {
        match self {
            Self::Client { source, .. } => of_client(source),
            Self::Failed(source) => of_code(source),
            _ => None,
        }
    }
}

fn of_code(error: &QRCodeLoginError) -> Option<SignInRefusal> {
    match error {
        QRCodeLoginError::SecureChannel(SecureChannelError::RendezvousChannel(error))
        | QRCodeLoginError::UserIdDiscovery(error) => of_http(error),
        QRCodeLoginError::OAuth(DeviceAuthorizationOAuthError::OAuth(error)) => {
            // Single sign-on is not what the user asked for here.
            of_oauth(error).filter(|refusal| *refusal != SignInRefusal::SsoNotOffered)
        }
        _ => None,
    }
}

fn of_client(error: &ClientError) -> Option<SignInRefusal> {
    match error {
        ClientError::Build {
            source: ClientBuildError::Http(error),
            ..
        } => of_http(error),
        _ => None,
    }
}

fn of_sdk(error: &matrix_sdk::Error) -> Option<SignInRefusal> {
    match error {
        matrix_sdk::Error::Http(error) => of_http(error),
        matrix_sdk::Error::OAuth(error) => of_oauth(error),
        _ => None,
    }
}

fn of_oauth(error: &OAuthError) -> Option<SignInRefusal> {
    match error {
        OAuthError::Discovery(OAuthDiscoveryError::NotSupported)
        | OAuthError::ClientRegistration(OAuthClientRegistrationError::NotSupported) => {
            Some(SignInRefusal::SsoNotOffered)
        }
        OAuthError::Discovery(OAuthDiscoveryError::Http(error)) => of_http(error),
        OAuthError::AuthorizationCode(OAuthAuthorizationCodeError::Cancelled) => {
            Some(SignInRefusal::Declined)
        }
        _ => None,
    }
}

fn of_http(error: &HttpError) -> Option<SignInRefusal> {
    match error {
        HttpError::Reqwest(_) => return Some(SignInRefusal::NoConnection),
        HttpError::Cached(error) => return of_http(error),
        _ => {}
    }
    let answer = error.as_client_api_error()?;
    match answer.error_kind() {
        Some(ErrorKind::UserDeactivated) => Some(SignInRefusal::AccountClosed),
        Some(ErrorKind::UserLocked) => Some(SignInRefusal::AccountLocked),
        Some(ErrorKind::LimitExceeded(limit)) => Some(SignInRefusal::TooManyAttempts {
            wait: limit.retry_after.as_ref().and_then(wait),
        }),
        _ if answer.status_code.as_u16() == 429 => {
            Some(SignInRefusal::TooManyAttempts { wait: None })
        }
        _ if answer.status_code.is_server_error() => Some(SignInRefusal::ServerTrouble),
        _ => None,
    }
}

fn wait(after: &RetryAfter) -> Option<Duration> {
    match after {
        RetryAfter::Delay(wait) => Some(*wait),
        RetryAfter::DateTime(at) => at.duration_since(SystemTime::now()).ok(),
    }
}
