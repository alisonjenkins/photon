//! Files handed straight to somebody (spec 021 B78): whom a chat is with, and the words their
//! devices and this one exchange. The file itself never comes by here.

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use futures_channel::mpsc::unbounded;
use matrix_sdk::Client;
use matrix_sdk::RoomState;
use matrix_sdk::deserialized_responses::AlgorithmInfo;
use matrix_sdk::deserialized_responses::EncryptionInfo;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::ruma::api::client::voip::get_turn_server_info;
use matrix_sdk::ruma::events::AnyToDeviceEvent;
use matrix_sdk::ruma::serde::Raw;
use photon_matrixrtc::direct_word::DirectWord;
use photon_platform::ui_wake;
use serde_json::Value;

use crate::SignedIn;
use crate::to_device::is_vouched_for;
use crate::verification::direct_target;

/// The most words that wait to be read. Whoever sends more has theirs dropped.
const MOST_WAITING: usize = 256;

/// Why nobody can be handed a file in a chat.
#[derive(Debug, thiserror::Error)]
pub enum DirectFileError {
    #[error("the chat is not a direct message with one other person")]
    NotDirect,
    #[error("none of their devices is known and signed by them")]
    NoDevice,
    #[error("they were verified, and their identity changed since")]
    IdentityChanged,
    #[error("their devices could not be looked up")]
    Lookup(#[from] matrix_sdk::Error),
}

/// The other person in a chat, and the devices a file can go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectPeer {
    pub user_id: String,
    pub devices: Vec<String>,
}

/// A word that came, and from which device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardDirectWord {
    pub user_id: String,
    pub device_id: String,
    /// What the sender is called in the chat.
    pub name: String,
    pub word: DirectWord,
}

/// The person `room_id` is with, and those of their devices that they vouch for.
///
/// A device that a homeserver added by itself is sent nothing. Nor is anybody whom the user
/// verified and whose identity changed since, until the user accepts that, as with messages.
///
/// # Errors
/// [`DirectFileError`] when the chat is not with one person, no device of theirs is known, or
/// their identity changed.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn direct_peer(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<DirectPeer, DirectFileError> {
    let client = &signed_in.client;
    let user = direct_target(client, room_id).map_err(|_| DirectFileError::NotDirect)?;
    // One they signed in on since the last message would be missing.
    let identity = client.encryption().request_user_identity(&user).await?;
    if identity.is_some_and(|identity| identity.has_verification_violation()) {
        return Err(DirectFileError::IdentityChanged);
    }
    let known = client.encryption().get_user_devices(&user).await?;
    let devices: Vec<_> = known
        .devices()
        .filter(matrix_sdk::encryption::identities::Device::is_cross_signed_by_owner)
        .map(|device| device.device_id().to_string())
        .collect();
    if devices.is_empty() {
        return Err(DirectFileError::NoDevice);
    }
    Ok(DirectPeer {
        user_id: user.to_string(),
        devices,
    })
}

/// The servers of the homeserver that tell a computer how the internet sees it. Empty when it
/// has none, or does not say.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn address_servers(signed_in: &SignedIn) -> Vec<String> {
    let request = get_turn_server_info::v3::Request::new();
    match signed_in.client.send(request).await {
        Ok(answer) => answer.uris,
        Err(error) => {
            tracing::info!(%error, "the homeserver names no server for addresses");
            Vec::new()
        }
    }
}

/// The words that come in one session. Drop it to stop listening.
pub struct DirectFileWatch {
    words: UnboundedReceiver<HeardDirectWord>,
    _handler: EventHandlerDropGuard,
}

impl std::fmt::Debug for DirectFileWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectFileWatch").finish_non_exhaustive()
    }
}

impl DirectFileWatch {
    /// Listens for `client`. Start it before the first sync.
    #[must_use]
    pub fn start(client: &Client) -> Self {
        let (sender, words) = unbounded();
        let handle = client.add_event_handler(
            move |raw: Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>, client: Client| {
                let sender = sender.clone();
                async move { heard(&raw, info, &client, &sender).await }
            },
        );
        Self {
            words,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// The next one, or `None` when nothing is waiting. Never blocks.
    pub fn try_next(&mut self) -> Option<HeardDirectWord> {
        self.words.try_recv().ok()
    }
}

/// The device an encrypted message came from, if its owner vouches for it. Somebody who never
/// wrote here before has devices this one has not heard of, so they are asked for once.
async fn vouched_device(client: &Client, info: &EncryptionInfo) -> Option<OwnedDeviceId> {
    if is_vouched_for(&info.verification_state) {
        return info.sender_device.clone();
    }
    let AlgorithmInfo::OlmV1Curve25519AesSha2 {
        curve25519_public_key_base64: key,
    } = &info.algorithm_info
    else {
        return None;
    };
    let encryption = client.encryption();
    let asked = encryption.request_user_identity(&info.sender).await;
    let identity = asked
        .inspect_err(|error| tracing::warn!(%error, "the sender's devices were not read"))
        .ok()??;
    if identity.has_verification_violation() {
        return None;
    }
    let devices = encryption.get_user_devices(&info.sender).await.ok()?;
    let device = devices.devices().find(|device| {
        let its_key = device.curve25519_key().map(|key| key.to_base64());
        its_key.as_ref() == Some(key) && device.is_cross_signed_by_owner()
    })?;
    Some(device.device_id().to_owned())
}

/// Passes on a word from a device its owner vouches for, in a chat with that person alone.
async fn heard(
    raw: &Raw<AnyToDeviceEvent>,
    info: Option<EncryptionInfo>,
    client: &Client,
    sender: &UnboundedSender<HeardDirectWord>,
) {
    let event_type = raw.get_field::<String>("type").ok().flatten();
    if event_type.as_deref() != Some(DirectWord::event_type().as_str()) {
        return;
    }
    let Some(info) = info else {
        tracing::warn!("dropped a word about a file that was not encrypted");
        return;
    };
    let content = raw.get_field::<Value>("content").ok().flatten();
    let Some(word) = content.as_ref().and_then(DirectWord::read) else {
        tracing::warn!("dropped a malformed word about a file");
        return;
    };
    let user = info.sender.clone();
    let with = direct_target(client, &word.room_id).ok();
    let room = client
        .rooms()
        .into_iter()
        .find(|room| room.room_id().as_str() == word.room_id && room.state() == RoomState::Joined);
    let Some(room) = room.filter(|_| with.as_ref() == Some(&user)) else {
        tracing::warn!("dropped a word about a file from outside a chat with its sender");
        return;
    };
    if client.is_user_ignored(&user).await || sender.len() >= MOST_WAITING {
        return;
    }
    let Some(device) = vouched_device(client, &info).await else {
        tracing::warn!("dropped a word about a file from a device nobody vouches for");
        return;
    };
    let member = room.get_member_no_sync(&user).await.ok().flatten();
    let name = member.map_or_else(|| user.to_string(), |member| member.name().to_owned());
    let word = HeardDirectWord {
        user_id: user.to_string(),
        device_id: device.to_string(),
        name,
        word,
    };
    if sender.unbounded_send(word).is_ok() {
        ui_wake::request();
    }
}
