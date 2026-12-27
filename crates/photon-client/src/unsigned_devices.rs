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
use matrix_sdk::encryption::identities::UserIdentity;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::{OwnedUserId, RoomId, UserId};
use matrix_sdk::send_queue::{LocalEchoContent, SendQueueRoomError};
use matrix_sdk::{Client, QueueWedgeError};
use serde::Deserialize;
use serde::Serialize;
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
    look_at_everyone(&client).await;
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
                // Whom this account verified counts only once its own identity is verified.
                let own = client.user_id().is_some_and(|own| users.contains(own));
                allow_all(&client, users).await;
                if own {
                    look_at_everyone(&client).await;
                }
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

/// Where the store keeps the last [`Look`].
const LOOKED: &[u8] = b"photon.unsigned_devices.looked";

/// How long a look through everyone's devices counts. Between two of them only changes are
/// looked at; one that was missed, as when the program ended just then, waits this long at most.
const LOOK_COUNTS_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// A finished look through the devices of everyone known.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Look {
    /// The public key of the account's identity then: whom it verified depends on it.
    identity: String,
    at_ms: u64,
}

impl Look {
    /// Whether this look still counts at `now_ms` for the account's `identity`.
    fn counts(&self, identity: &str, now_ms: u64) -> bool {
        let age = now_ms.checked_sub(self.at_ms);
        self.identity == identity && age.is_some_and(|age| age < LOOK_COUNTS_MS)
    }
}

/// Allow such devices of everyone known, unless that was done lately. It reads the store for
/// each person, and nearly nobody's devices changed since the last start.
async fn look_at_everyone(client: &Client) {
    let encryption = client.encryption();
    let Some(own) = client.user_id() else { return };
    let identity = match encryption.get_user_identity(own).await {
        // Without a verified identity of its own, the account has verified nobody.
        Ok(identity) => identity.filter(UserIdentity::is_verified),
        Err(error) => {
            tracing::warn!(%error, "the account's own identity was not read");
            return;
        }
    };
    let Some(key) = identity.and_then(|identity| identity.master_key().get_first_key()) else {
        return;
    };
    let now = Look {
        identity: key.to_base64(),
        at_ms: MilliSecondsSinceUnixEpoch::now().get().into(),
    };
    if last_look(client)
        .await
        .is_some_and(|last| last.counts(&now.identity, now.at_ms))
    {
        return;
    }
    let users = match encryption.tracked_users().await {
        Ok(users) => users,
        Err(error) => {
            tracing::warn!(%error, "known people not read");
            return;
        }
    };
    if allow_all(client, users).await {
        keep_look(client, &now).await;
    }
}

async fn last_look(client: &Client) -> Option<Look> {
    match client.state_store().get_custom_value(LOOKED).await {
        // One that makes no sense is as good as none: everyone is looked at again.
        Ok(kept) => serde_json::from_slice(&kept?).ok(),
        Err(error) => {
            tracing::warn!(%error, "the last look at everyone's devices was not read");
            None
        }
    }
}

async fn keep_look(client: &Client, look: &Look) {
    let Ok(look) = serde_json::to_vec(look) else {
        return;
    };
    if let Err(error) = client.state_store().set_custom_value(LOOKED, look).await {
        tracing::warn!(%error, "the look at everyone's devices was not noted");
    }
}

/// Whether it worked for all of `users`.
async fn allow_all(client: &Client, users: impl IntoIterator<Item = OwnedUserId>) -> bool {
    let mut all = true;
    for user_id in users {
        if let Err(error) = allow(client, &user_id).await {
            tracing::warn!(%error, "unverified devices not allowed");
            all = false;
        }
    }
    all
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_counts_for_a_week_and_only_for_the_same_identity() {
        let look = Look {
            identity: "KEY".to_owned(),
            at_ms: 1_000,
        };
        assert!(look.counts("KEY", 1_000));
        assert!(look.counts("KEY", 999 + LOOK_COUNTS_MS));
        assert!(!look.counts("KEY", 1_000 + LOOK_COUNTS_MS));
        assert!(!look.counts("NEW", 1_000));
        assert!(!look.counts("KEY", 999), "the clock was set back");
    }
}
