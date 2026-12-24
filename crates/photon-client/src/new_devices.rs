//! Sessions ("devices" in Matrix) that signed in to the account since this one did.
//!
//! The sessions the account has when this first runs are taken as the user's own, and which
//! those are is kept in the client's store. Any other one is new until the user says it is
//! theirs or verifies it. A session without encryption keys never shows up here: the homeserver
//! tells clients about keys, not about sign-ins.

use std::collections::BTreeSet;

use futures_util::FutureExt as _;
use futures_util::StreamExt as _;
use futures_util::pin_mut;
use futures_util::select;
use matrix_sdk::Client;
use matrix_sdk::HttpError;
use matrix_sdk::StoreError;
use photon_types::CorrelationId;
use tokio::sync::mpsc;
use tracing::Instrument as _;

use crate::rooms::TaskGuard;
use crate::rooms::spawn_guarded;

/// The key in the client's store under which the known sessions are kept.
const KNOWN: &[u8] = b"photon.known_devices";

/// A session of the account that nobody has said is theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDevice {
    pub device_id: String,
    /// What it calls itself, if it says.
    pub name: Option<String>,
}

/// Why the known sessions could not be read or saved.
#[derive(Debug, thiserror::Error)]
enum KnownDevicesError {
    #[error("the homeserver did not list the account's sessions")]
    List(#[source] HttpError),
    #[error("the known sessions could not be read or saved")]
    Store(#[from] StoreError),
    #[error("the known sessions are not in a form Photon wrote")]
    Format(#[from] serde_json::Error),
    #[error("the account's keys could not be read")]
    Keys(#[from] matrix_sdk::Error),
}

/// Follows the new sessions of one client's account. Dropping it stops that.
#[derive(Debug)]
pub struct NewDevicesWatch {
    lists: mpsc::UnboundedReceiver<Vec<NewDevice>>,
    accepted: mpsc::UnboundedSender<Vec<String>>,
    _task: TaskGuard,
}

impl NewDevicesWatch {
    /// Start following. The first list comes once the account's sessions are known, and may be
    /// empty.
    #[must_use]
    pub fn start(client: &Client, session_id: &CorrelationId) -> Self {
        let (tx, lists) = mpsc::unbounded_channel();
        let (accepted, accepts) = mpsc::unbounded_channel();
        let span = tracing::info_span!("new_devices.follow", %session_id);
        let task = spawn_guarded(follow(client.clone(), tx, accepts).instrument(span));
        Self {
            lists,
            accepted,
            _task: task,
        }
    }

    /// The newest list since the last call, or `None` when nothing changed. Never blocks.
    pub fn try_latest(&mut self) -> Option<Vec<NewDevice>> {
        let mut latest = None;
        while let Ok(list) = self.lists.try_recv() {
            latest = Some(list);
        }
        latest
    }

    /// Take the sessions `device_ids` as the user's own, now and on the next launch.
    pub fn accept(&self, device_ids: Vec<String>) {
        if self.accepted.send(device_ids).is_err() {
            tracing::warn!("new sessions are not followed; nothing to accept");
        }
    }
}

async fn follow(
    client: Client,
    tx: mpsc::UnboundedSender<Vec<NewDevice>>,
    mut accepts: mpsc::UnboundedReceiver<Vec<String>>,
) {
    let encryption = client.encryption();
    // Subscribed before the first look, so a session that signs in meanwhile is not missed.
    let (devices, identities) = match (
        encryption.devices_stream().await,
        encryption.user_identities_stream().await,
    ) {
        (Ok(devices), Ok(identities)) => (devices.fuse(), identities.fuse()),
        (Err(error), _) | (_, Err(error)) => {
            tracing::warn!(%error, "new sessions are not followed");
            return;
        }
    };
    pin_mut!(devices, identities);
    let own = client.user_id().map(ToOwned::to_owned);
    let Some(own) = own else { return };
    let mut known = None;
    let mut told = None;
    loop {
        match look(&client, &mut known).await {
            Ok(new) => {
                if told.as_ref() != Some(&new) {
                    tracing::info!(new = new.len(), "sessions nobody vouched for");
                    if tx.send(new.clone()).is_err() {
                        return;
                    }
                    told = Some(new);
                    photon_platform::ui_wake::request();
                }
            }
            // The next change tries again.
            Err(error) => tracing::warn!(
                %error, cause = ?std::error::Error::source(&error),
                "new sessions not looked for"
            ),
        }
        loop {
            let accept = accepts.recv().fuse();
            pin_mut!(accept);
            select! {
                changed = devices.next() => {
                    let Some(changed) = changed else { return };
                    if changed.new.contains_key(&own) || changed.changed.contains_key(&own) {
                        break;
                    }
                }
                changed = identities.next() => {
                    let Some(changed) = changed else { return };
                    if changed.new.contains_key(&own) || changed.changed.contains_key(&own) {
                        break;
                    }
                }
                accepted = accept => {
                    let Some(accepted) = accepted else { return };
                    if let Some(known) = &mut known {
                        known.extend(accepted);
                        if let Err(error) = save(&client, known).await {
                            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "known sessions not saved");
                        }
                    }
                    break;
                }
            }
        }
    }
}

/// The sessions with keys that are neither in `known` nor verified. A verified one joins
/// `known`, so that a later reset of the account's identity does not make it new again.
async fn look(
    client: &Client,
    known: &mut Option<BTreeSet<String>>,
) -> Result<Vec<NewDevice>, KnownDevicesError> {
    let known = match known {
        Some(known) => known,
        None => known.insert(read_or_begin(client).await?),
    };
    let Some(own) = client.user_id() else {
        return Ok(Vec::new());
    };
    let mut new = Vec::new();
    let mut verified = false;
    for device in client.encryption().get_user_devices(own).await?.devices() {
        let id = device.device_id();
        // A dehydrated device is where the account keeps keys while signed out: nobody uses it.
        if client.device_id() == Some(id) || device.is_dehydrated() || known.contains(id.as_str()) {
            continue;
        }
        if device.is_verified() {
            verified |= known.insert(id.to_string());
            continue;
        }
        new.push(NewDevice {
            device_id: id.to_string(),
            name: device
                .display_name()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(ToOwned::to_owned),
        });
    }
    if verified {
        save(client, known).await?;
    }
    new.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    Ok(new)
}

/// The sessions saved as known or, the first time, every one the account has.
async fn read_or_begin(client: &Client) -> Result<BTreeSet<String>, KnownDevicesError> {
    if let Some(saved) = client.state_store().get_custom_value(KNOWN).await? {
        return Ok(serde_json::from_slice(&saved)?);
    }
    let listed = client.devices().await.map_err(KnownDevicesError::List)?;
    let known = listed
        .devices
        .into_iter()
        .map(|device| device.device_id.to_string())
        .collect();
    save(client, &known).await?;
    tracing::info!("the sessions of today are taken as known");
    Ok(known)
}

async fn save(client: &Client, known: &BTreeSet<String>) -> Result<(), KnownDevicesError> {
    let known = serde_json::to_vec(known)?;
    client.state_store().set_custom_value(KNOWN, known).await?;
    Ok(())
}
