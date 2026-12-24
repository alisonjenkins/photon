//! Keeps messages going to the devices people have not verified themselves.
//!
//! The SDK has one setting that holds messages back when someone verified has a new identity,
//! which Photon wants, and it also holds them back from everyone when a verified person, this
//! account included, has a device they never verified. One forgotten old session would then stop
//! every message. This marks such devices as allowed, so only a new identity holds messages.

use std::collections::BTreeSet;
use std::pin::pin;

use futures_util::{FutureExt as _, StreamExt as _, pin_mut, select};
use matrix_sdk::encryption::LocalTrust;
use matrix_sdk::ruma::{OwnedUserId, RoomId, UserId};
use matrix_sdk::send_queue::{LocalEchoContent, SendQueueRoomError};
use matrix_sdk::{Client, QueueWedgeError};
use tokio::sync::broadcast;

use crate::rooms::{TaskGuard, spawn_guarded};

/// Allows the devices of verified people that those people have not verified. Dropping it stops
/// the background task.
#[derive(Debug)]
pub struct UnsignedDevices {
    _task: TaskGuard,
}

impl UnsignedDevices {
    /// Allow such devices of everyone `client` knows, now and as they appear.
    #[must_use]
    pub fn allow(client: &Client) -> Self {
        // Subscribed here, not inside the task: an error before the task first runs counts.
        let errors = client.send_queue().subscribe_errors();
        let task = spawn_guarded(follow(client.clone(), errors));
        Self { _task: task }
    }
}

async fn follow(client: Client, mut errors: broadcast::Receiver<SendQueueRoomError>) {
    let encryption = client.encryption();
    let (devices, identities) = match (
        encryption.devices_stream().await,
        encryption.user_identities_stream().await,
    ) {
        (Ok(devices), Ok(identities)) => (devices, identities),
        (Err(error), _) | (_, Err(error)) => {
            tracing::warn!(%error, "unverified devices are not followed");
            return;
        }
    };
    let mut devices = pin!(devices.fuse());
    let mut identities = pin!(identities.fuse());
    match encryption.tracked_users().await {
        Ok(users) => allow_all(&client, users).await,
        Err(error) => tracing::warn!(%error, "known people not read"),
    }
    loop {
        let error = errors.recv().fuse();
        pin_mut!(error);
        select! {
            changed = devices.next() => {
                let Some(changed) = changed else { return };
                let users: BTreeSet<_> =
                    changed.new.into_keys().chain(changed.changed.into_keys()).collect();
                allow_all(&client, users).await;
            }
            changed = identities.next() => {
                let Some(changed) = changed else { return };
                let users: BTreeSet<_> =
                    changed.new.into_keys().chain(changed.changed.into_keys()).collect();
                allow_all(&client, users).await;
            }
            // A message can meet a new device before it is allowed here.
            failed = error => match failed {
                Ok(failed) => {
                    if let QueueWedgeError::InsecureDevices { user_device_map } =
                        QueueWedgeError::from(&*failed.error)
                    {
                        allow_all(&client, user_device_map.into_keys()).await;
                        send_held(&client, &failed.room_id).await;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

async fn allow_all(client: &Client, users: impl IntoIterator<Item = OwnedUserId>) {
    for user_id in users {
        if let Err(error) = allow(client, &user_id).await {
            tracing::warn!(%error, "unverified devices not allowed");
        }
    }
}

/// Allow the devices of `user_id` that they have not verified, if this account verified them.
/// Someone else's devices never hold a message, so nothing is written about those.
async fn allow(client: &Client, user_id: &UserId) -> Result<(), matrix_sdk::Error> {
    let encryption = client.encryption();
    let identity = encryption.get_user_identity(user_id).await?;
    if !identity.is_some_and(|identity| identity.is_verified()) {
        return Ok(());
    }
    for device in encryption.get_user_devices(user_id).await?.devices() {
        if device.local_trust_state() == LocalTrust::Unset && !device.is_cross_signed_by_owner() {
            device.set_local_trust(LocalTrust::Ignored).await?;
            tracing::debug!("an unverified device may get messages");
        }
    }
    Ok(())
}

/// Send what `room_id` holds back only for unverified devices, oldest first.
async fn send_held(client: &Client, room_id: &RoomId) {
    let Some(room) = client.get_room(room_id) else {
        return;
    };
    let held = match room.send_queue().subscribe().await {
        Ok((held, _)) => held,
        Err(error) => {
            tracing::warn!(%room_id, %error, "unsent messages not read");
            return;
        }
    };
    for echo in held {
        let LocalEchoContent::Event {
            send_handle,
            send_error: Some(QueueWedgeError::InsecureDevices { .. }),
            ..
        } = echo.content
        else {
            continue;
        };
        if let Err(error) = send_handle.unwedge().await {
            tracing::warn!(%room_id, %error, "a held message stays unsent");
        }
    }
}
