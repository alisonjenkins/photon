//! Signing another device in with a QR code this one shows (MSC4108).
//!
//! The other device scans the code and shows two digits, which the user types here: that proves
//! nobody sits between the two. The homeserver's web page then asks the user to allow the new
//! device, and this one hands over the account's keys, so the new device starts out verified.

use std::pin::pin;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::{FutureExt as _, StreamExt as _, select};
use matrix_sdk::Client;
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, ContinuationMessageSender, GeneratedQrProgress, GrantLoginProgress,
    LoginFailureReason, QRCodeGrantLoginError, QrCodeLoginSupport,
};

use crate::CorrelationId;

/// How far linking a device has come.
#[derive(Clone, PartialEq, Eq)]
pub enum LinkStep {
    /// Show these bytes as a QR code. They let whoever scans them start a sign-in.
    Code(Vec<u8>),
    /// The other device scanned the code and shows the digits to answer with
    /// [`LinkCommand::Digits`].
    Scanned,
    /// The user allows the new device on this web page. Answer with [`LinkCommand::PageOpened`].
    Allow(String),
    /// The new device is signed in, and is being sent the account's keys.
    SendingKeys,
}

// The code and the page both let someone in, so they stay out of logs.
impl std::fmt::Debug for LinkStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Code(_) => "Code(..)",
            Self::Scanned => "Scanned",
            Self::Allow(_) => "Allow(..)",
            Self::SendingKeys => "SendingKeys",
        })
    }
}

/// What the user does while a device is being linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkCommand {
    /// The digits the other device shows.
    Digits(u8),
    /// The web page is open.
    PageOpened,
}

/// Why a device was not linked.
#[derive(Debug, thiserror::Error)]
pub enum LinkDeviceError {
    #[error("the homeserver does not sign devices in with a QR code")]
    NotOffered,
    #[error("this session does not hold the account's keys")]
    NoKeys,
    #[error("the digits were not those the other device showed")]
    WrongDigits,
    #[error("the code or the sign-in expired")]
    Expired,
    #[error("the linking was given up")]
    Cancelled,
    #[error("the homeserver was not asked whether it signs devices in with a QR code")]
    Support(#[source] Box<matrix_sdk::Error>),
    /// Which message is left out: it can hold what signs the device in.
    #[error("the other device sent a message that was not expected")]
    Unexpected,
    #[error("the device was not linked")]
    Failed(#[source] Box<QRCodeGrantLoginError>),
}

impl From<QRCodeGrantLoginError> for LinkDeviceError {
    fn from(error: QRCodeGrantLoginError) -> Self {
        match error {
            QRCodeGrantLoginError::MissingSecretsBackup(_) => Self::NoKeys,
            QRCodeGrantLoginError::InvalidCheckCode => Self::WrongDigits,
            QRCodeGrantLoginError::NotFound
            | QRCodeGrantLoginError::LoginFailure {
                reason: LoginFailureReason::AuthorizationExpired,
            } => Self::Expired,
            QRCodeGrantLoginError::LoginFailure {
                reason: LoginFailureReason::UserCancelled,
            } => Self::Cancelled,
            QRCodeGrantLoginError::NoSupportedProtocols => Self::NotOffered,
            QRCodeGrantLoginError::UnexpectedMessage { .. } => Self::Unexpected,
            other => Self::Failed(Box::new(other)),
        }
    }
}

/// What the SDK waits for.
#[derive(Debug, Default)]
struct Waiting {
    digits: Option<CheckCodeSender>,
    page: Option<ContinuationMessageSender>,
}

/// Link another device: send each step to `steps`, and take the user's answers from `commands`.
/// Dropping the sender of `commands` gives up.
///
/// # Errors
/// [`LinkDeviceError`] when the device was not linked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "devices.link", skip_all, fields(session_id = %session_id))]
pub async fn link_device(
    client: &Client,
    session_id: &CorrelationId,
    steps: UnboundedSender<LinkStep>,
    mut commands: UnboundedReceiver<LinkCommand>,
) -> Result<(), LinkDeviceError> {
    let oauth = client.oauth();
    let support = oauth
        .check_qr_grant_login_support()
        .await
        .map_err(|error| LinkDeviceError::Support(Box::new(error)))?;
    if !matches!(support, QrCodeLoginSupport::ScanAndGenerate) {
        tracing::info!(?support, "devices cannot be linked by showing a code");
        return Err(LinkDeviceError::NotOffered);
    }
    let grant = oauth.grant_login_with_qr_code().generate();
    let mut progress = pin!(grant.subscribe_to_progress().fuse());
    let mut grant = pin!(grant.into_future().fuse());
    let mut waiting = Waiting::default();
    loop {
        select! {
            state = progress.next() => {
                if let Some(step) = state.and_then(|state| waiting.step(state)) {
                    tracing::info!(?step, "linking a device");
                    // Nobody listens once the user gave up, which `commands` tells too.
                    let _ = steps.unbounded_send(step);
                }
            }
            command = commands.next() => {
                if let Some(command) = command {
                    waiting.answer(command).await;
                    continue;
                }
                tracing::info!("linking a device was given up");
                if let Some(page) = waiting.page.take()
                    && page.cancel().await.is_ok()
                {
                    // The SDK tells the other device, and ends with that.
                    let _ = grant.as_mut().await;
                }
                return Err(LinkDeviceError::Cancelled);
            }
            ended = grant => {
                ended?;
                tracing::info!("linked a device");
                return Ok(());
            }
        }
    }
}

impl Waiting {
    /// Keep what the SDK waits for, and say which step that is.
    fn step(&mut self, state: GrantLoginProgress<GeneratedQrProgress>) -> Option<LinkStep> {
        match state {
            GrantLoginProgress::Starting | GrantLoginProgress::Done => None,
            GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(code)) => {
                Some(LinkStep::Code(code.to_bytes()))
            }
            GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(
                digits,
            )) => {
                self.digits = Some(digits);
                Some(LinkStep::Scanned)
            }
            GrantLoginProgress::WaitingForAuth {
                verification_uri,
                continuation_sender,
            } => {
                self.page = Some(continuation_sender);
                Some(LinkStep::Allow(verification_uri.into()))
            }
            GrantLoginProgress::SyncingSecrets => Some(LinkStep::SendingKeys),
        }
    }

    /// Pass `command` on, if the SDK waits for it.
    async fn answer(&mut self, command: LinkCommand) {
        let sent = match command {
            LinkCommand::Digits(digits) => match self.digits.take() {
                Some(waiting) => waiting.send(digits).await,
                None => return,
            },
            LinkCommand::PageOpened => match self.page.take() {
                Some(waiting) => waiting.confirm().await,
                None => return,
            },
        };
        if let Err(error) = sent {
            tracing::warn!(%error, "an answer for the other device was not taken");
        }
    }
}
