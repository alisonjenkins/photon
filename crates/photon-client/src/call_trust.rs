//! What this account's keys know about the people and devices in a call.

use futures_util::{StreamExt as _, stream};
use matrix_sdk::Client;
use matrix_sdk::encryption::CryptoStoreError;
use matrix_sdk::ruma::{OwnedDeviceId, UserId};
use photon_api::call_trust::CallTrust;
use tokio::sync::mpsc;

use crate::rooms::{TaskGuard, spawn_guarded};

/// Why the people in a call could not be checked.
#[derive(Debug, thiserror::Error)]
pub enum CallTrustError {
    #[error("the known devices and identities could not be read")]
    Store(#[from] CryptoStoreError),
}

/// Says when any device or identity this account knows changed. Dropping it stops watching.
#[derive(Debug)]
pub struct TrustWatch {
    /// Holds one: several changes before the next look are one look.
    changes: mpsc::Receiver<()>,
    _task: TaskGuard,
}

impl TrustWatch {
    #[must_use]
    pub fn start(client: &Client) -> Self {
        let (tx, changes) = mpsc::channel(1);
        let task = spawn_guarded(follow(client.clone(), tx));
        Self {
            changes,
            _task: task,
        }
    }

    /// Whether anything changed since the last call. Never blocks, and wakes the UI for the
    /// next change as [`TypingWatch`](crate::TypingWatch) does.
    pub fn try_changed(&mut self) -> bool {
        let mut changed = false;
        while photon_platform::ui_wake::poll_once(|cx| self.changes.poll_recv(cx))
            == Some(Some(()))
        {
            changed = true;
        }
        changed
    }
}

async fn follow(client: Client, tx: mpsc::Sender<()>) {
    let encryption = client.encryption();
    let (devices, identities) = match (
        encryption.devices_stream().await,
        encryption.user_identities_stream().await,
    ) {
        (Ok(devices), Ok(identities)) => (devices, identities),
        (Err(error), _) | (_, Err(error)) => {
            tracing::warn!(%error, "changes to devices and identities are not followed");
            return;
        }
    };
    let mut changes = std::pin::pin!(stream::select(
        devices.map(drop),
        identities.map(drop),
    ));
    while changes.next().await.is_some() {
        if matches!(tx.try_send(()), Err(mpsc::error::TrySendError::Closed(()))) {
            return;
        }
    }
}

/// What is known about each of `devices`, (user id, device id) pairs, in their order. Reads
/// what is stored and asks no homeserver.
///
/// # Errors
/// When the store cannot be read.
pub async fn call_device_trust(
    client: &Client,
    devices: Vec<(String, String)>,
) -> Result<Vec<(String, CallTrust)>, CallTrustError> {
    let mut answers = Vec::with_capacity(devices.len());
    for (user, device) in devices {
        let trust = device_trust(client, &user, device.into()).await?;
        answers.push((user, trust));
    }
    Ok(answers)
}

async fn device_trust(
    client: &Client,
    user: &str,
    device: OwnedDeviceId,
) -> Result<CallTrust, CallTrustError> {
    let Ok(user) = UserId::parse(user) else {
        return Ok(CallTrust::UnknownDevice);
    };
    let encryption = client.encryption();
    let identity = encryption.get_user_identity(&user).await?;
    if identity
        .as_ref()
        .is_some_and(matrix_sdk::encryption::identities::UserIdentity::has_verification_violation)
    {
        return Ok(CallTrust::IdentityChanged);
    }
    Ok(match encryption.get_device(&user, &device).await? {
        None => CallTrust::UnknownDevice,
        Some(device) if !device.is_cross_signed_by_owner() => CallTrust::UnsignedDevice,
        Some(_) if identity.is_some_and(|identity| identity.is_verified()) => CallTrust::Verified,
        Some(_) => CallTrust::Unverified,
    })
}
