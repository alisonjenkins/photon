//! The `ToDevicePort` the call key exchange sends through, and the feed of call key events that
//! arrive, over the signed-in client.
//!
//! Decided overnight, review: the send goes through `Client::send_encrypted_to_device` (the
//! SDK's `experimental-send-custom-to-device` feature), which Olm-encrypts for exactly the
//! requested device and never sends plaintext. A device the SDK does not know is a failed send,
//! never a plaintext or all-devices fallback. Native only, like [`crate::http`].
//!
//! Decided overnight, review: the feed takes only events the SDK decrypted. A to-device event
//! that arrived in the clear (a homeserver or another user injecting one) is dropped, because
//! the sender of a plaintext event is not authenticated and a call key must not come from there.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_matrixrtc::keys::{EVENT_TYPE, Recipient};
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::quick_keys;
use photon_matrixrtc::screen_control::ControlWord;
use photon_matrixrtc::share_mark::ShareMark;
use photon_matrixrtc::to_device::{
    ReceivedToDevice, ToDeviceBatch, ToDeviceError, ToDeviceMessage, ToDevicePort,
};
use photon_matrixrtc::watch_word::WatchWord;
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use matrix_sdk::Client;
use matrix_sdk::deserialized_responses::{EncryptionInfo, VerificationLevel, VerificationState};
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::events::{AnyToDeviceEvent, AnyToDeviceEventContent, ToDeviceEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::to_device::DeviceIdOrAllDevices;
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId, UserId};
use serde_json::Value;

/// How long a send waits for the devices this client does not know yet. Well under the time after
/// which the call gives the whole send up.
const DEVICE_PATIENCE: Duration = Duration::from_secs(5);

/// Sends Olm-encrypted to-device messages with the SDK.
#[derive(Clone)]
pub struct ClientToDevice {
    client: Client,
}

impl std::fmt::Debug for ClientToDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientToDevice").finish_non_exhaustive()
    }
}

impl ClientToDevice {
    #[must_use]
    pub const fn new(client: Client) -> Self {
        Self { client }
    }

    /// Those of `recipients` whose device this client knows, and those whose device it does not
    /// know yet. One that names no user counts as known: no wait would make it reachable.
    async fn by_known_device(
        &self,
        recipients: Vec<Recipient>,
    ) -> Result<(Vec<Recipient>, Vec<Recipient>), ToDeviceError> {
        let encryption = self.client.encryption();
        let (mut known, mut unknown) = (Vec::new(), Vec::new());
        for recipient in recipients {
            let is_known = match <&UserId>::try_from(recipient.user_id.as_str()) {
                Ok(user_id) => encryption
                    .get_device(user_id, recipient.device_id.as_str().into())
                    .await
                    .map_err(|_| refused("the known devices could not be read"))?
                    .is_some(),
                Err(_) => true,
            };
            if is_known {
                known.push(recipient);
            } else {
                unknown.push(recipient);
            }
        }
        Ok((known, unknown))
    }

    /// Sends to all of `recipients` in as few requests as the SDK makes of it, and says who
    /// missed it.
    async fn send_to(
        &self,
        event_type: &ToDeviceEventType,
        recipients: Vec<Recipient>,
        content: Raw<AnyToDeviceEventContent>,
    ) -> Result<Vec<Recipient>, ToDeviceError> {
        let mut devices = BTreeMap::<OwnedUserId, Vec<DeviceIdOrAllDevices>>::new();
        let mut missed = Vec::new();
        for recipient in recipients {
            if let Ok(user_id) = OwnedUserId::try_from(recipient.user_id.as_str()) {
                let device_id = OwnedDeviceId::from(recipient.device_id.as_str());
                devices
                    .entry(user_id)
                    .or_default()
                    .push(DeviceIdOrAllDevices::DeviceId(device_id));
            } else {
                missed.push(recipient);
            }
        }
        if devices.is_empty() {
            return Ok(missed);
        }
        let failed = self
            .client
            .send_encrypted_to_device(event_type, devices, content)
            .await
            // The SDK's error text can name the homeserver; the port's contract allows no content.
            .map_err(|_| refused("the encrypted send failed"))?;
        missed.extend(failed.iter().flat_map(|(user_id, devices)| {
            devices
                .iter()
                .map(|device_id| Recipient::new(user_id.as_str(), device_id.as_str()))
        }));
        Ok(missed)
    }
}

fn refused(reason: &str) -> ToDeviceError {
    ToDeviceError {
        reason: reason.to_owned(),
    }
}

impl ToDevicePort for ClientToDevice {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        if OwnedUserId::try_from(message.user_id.as_str()).is_err() {
            return Err(refused("the recipient user id is not valid"));
        }
        let missed = self
            .send_batch(ToDeviceBatch {
                event_type: message.event_type,
                recipients: vec![Recipient::new(&message.user_id, &message.device_id)],
                content: message.content,
            })
            .await?;
        if missed.is_empty() {
            Ok(())
        } else {
            Err(refused("the device is unknown or could not be reached"))
        }
    }

    async fn send_batch(&self, batch: ToDeviceBatch) -> Result<Vec<Recipient>, ToDeviceError> {
        let content = Raw::new(&batch.content)
            .map_err(|_| refused("the content is not valid JSON"))?
            .cast_unchecked();
        let event_type = ToDeviceEventType::from(batch.event_type.as_str());
        // From before the devices are looked up, so that none is learnt of unheard.
        let learnt = self
            .client
            .encryption()
            .devices_stream()
            .await
            .map_err(|_| refused("the client is not signed in"))?;
        let mut learnt = std::pin::pin!(learnt);
        let mut patience = std::pin::pin!(matrix_sdk::sleep::sleep(DEVICE_PATIENCE));
        let (known, mut unknown) = self.by_known_device(batch.recipients).await?;
        let mut missed = self.send_to(&event_type, known, content.clone()).await?;
        // Somebody who has just come into the room is in the call before the homeserver was asked
        // for their devices. The answer is on its way, and comes sooner than another try.
        while !unknown.is_empty() {
            match select(learnt.next(), patience.as_mut()).await {
                Either::Left((Some(_), _)) => {
                    let (known, still_unknown) = self.by_known_device(unknown).await?;
                    unknown = still_unknown;
                    if known.is_empty() {
                        continue;
                    }
                    let sent = self
                        .send_to(&event_type, known.clone(), content.clone())
                        .await;
                    // The others have theirs, so a failure is these recipients' alone.
                    missed.extend(sent.unwrap_or(known));
                }
                Either::Left((None, _)) | Either::Right(_) => break,
            }
        }
        missed.append(&mut unknown);
        Ok(missed)
    }
}

/// How many call key events the inbox keeps for calls not joined yet. A peer sends one per key
/// it rotates to each device in the call, so this covers several calls' worth of rotations.
const BACKLOG_LIMIT: usize = 64;

/// The decrypted call key events this device receives, kept from sign-in on. What
/// the others say of themselves ([`PeerWord`]) comes the same way, and only reaches a running
/// call.
///
/// A peer that sees this device's membership sends its key at once, and may never send it again.
/// When this device's membership is still live from a run that ended without leaving, the peer
/// sends its key during the first sync, before this run joins the call. A feed started at join
/// would never see it and every frame from that peer stays undecryptable, so the inbox starts
/// before the first sync and replays what it kept to each new [`CallKeyFeed`] for that room.
#[derive(Clone)]
pub struct CallKeyInbox {
    shared: Arc<Mutex<Shared>>,
    _handler: Arc<EventHandlerDropGuard>,
}

impl std::fmt::Debug for CallKeyInbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallKeyInbox").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Shared {
    backlog: VecDeque<ReceivedToDevice>,
    subscribers: Vec<Subscriber>,
    next_id: u64,
}

struct Subscriber {
    id: u64,
    room_id: String,
    sender: UnboundedSender<ReceivedToDevice>,
}

fn room_of(event: &ReceivedToDevice) -> Option<&str> {
    event.content.get("room_id").and_then(Value::as_str)
}

impl Shared {
    /// Keeps `event` and hands it to every feed for its room.
    fn receive(&mut self, event: ReceivedToDevice) {
        let room = room_of(&event).map(str::to_owned);
        let mut delivered = false;
        self.subscribers.retain(|subscriber| {
            if room.as_deref() != Some(subscriber.room_id.as_str()) {
                return true;
            }
            let sent = subscriber.sender.unbounded_send(event.clone()).is_ok();
            delivered |= sent;
            sent
        });
        // Only a key is worth keeping: who watches a share is told to a running call.
        if event.event_type != EVENT_TYPE {
            return;
        }
        if !delivered {
            tracing::info!(
                sender = %event.user_id,
                device_id = %event.device_id,
                "kept a call key that arrived with no call open for its room"
            );
        }
        self.backlog.push_back(event);
        if self.backlog.len() > BACKLOG_LIMIT {
            self.drop_one();
        }
    }

    /// Drops the oldest event of whoever has the most waiting, so nobody's keys crowd out
    /// another person's.
    fn drop_one(&mut self) {
        let mut waiting: HashMap<&str, usize> = HashMap::new();
        for event in &self.backlog {
            let count = waiting.entry(&event.user_id).or_default();
            *count = count.saturating_add(1);
        }
        let most = waiting.values().max().copied();
        let oldest = self
            .backlog
            .iter()
            .position(|event| waiting.get(event.user_id.as_str()).copied() == most);
        if let Some(oldest) = oldest {
            self.backlog.remove(oldest);
        }
    }

    /// A new feed for `room_id`, already holding what was kept for that room.
    fn subscribe(&mut self, room_id: &str) -> (u64, UnboundedReceiver<ReceivedToDevice>) {
        let (sender, events) = unbounded();
        for event in self
            .backlog
            .iter()
            .filter(|event| room_of(event) == Some(room_id))
        {
            // The receiver is still in hand here, so the send cannot fail.
            let _ = sender.unbounded_send(event.clone());
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.subscribers.push(Subscriber {
            id,
            room_id: room_id.to_owned(),
            sender,
        });
        (id, events)
    }
}

impl CallKeyInbox {
    /// Starts keeping call key events. Start it before the client's first sync; events that
    /// arrive before it exists are not seen. Dropping every clone and feed stops it.
    #[must_use]
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::arc_with_non_send_sync,
            reason = "the SDK's handler guard is !Send in the browser, which has one thread"
        )
    )]
    pub fn start(client: &Client) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let into = Arc::clone(&shared);
        let handle = client.add_event_handler(
            move |raw: Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>| {
                let into = Arc::clone(&into);
                async move {
                    if let Some(received) = call_key(&raw, info) {
                        into.lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .receive(received);
                    }
                }
            },
        );
        Self {
            shared,
            _handler: Arc::new(client.event_handler_drop_guard(handle)),
        }
    }

    /// The call key events for `room_id`: those kept so far, oldest first, then each new one.
    #[must_use]
    pub fn feed(&self, room_id: &str) -> CallKeyFeed {
        let (id, events) = self
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .subscribe(room_id);
        CallKeyFeed {
            events,
            guard: FeedGuard {
                id,
                inbox: self.clone(),
            },
        }
    }
}

/// A decrypted call key event, a [`PeerWord`], a [`ControlWord`] or a [`ShareMark`],
/// or `None` for any other event or one that cannot be trusted.
fn call_key(raw: &Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>) -> Option<ReceivedToDevice> {
    let event_type = raw.get_field::<String>("type").ok().flatten()?;
    let known = event_type == WatchWord::event_type()
        || event_type == EVENT_TYPE
        || PeerWord::of(&event_type).is_some()
        || event_type == quick_keys::event_type()
        || event_type == ControlWord::event_type()
        || event_type == ShareMark::event_type();
    if !known {
        return None;
    }
    let Some(info) = info else {
        tracing::warn!("dropped a call key event that was not encrypted");
        return None;
    };
    let Some(device_id) = info.sender_device else {
        tracing::warn!("dropped a call key event from an unknown device");
        return None;
    };
    // It leads to this computer's mouse and keyboard, so a device that a homeserver could have
    // added to somebody's account by itself has no say in it.
    if event_type == ControlWord::event_type() && !is_vouched_for(&info.verification_state) {
        tracing::warn!("dropped a word about controlling a screen from an unverified device");
        return None;
    }
    let Ok(Some(content)) = raw.get_field::<Value>("content") else {
        tracing::warn!("dropped a call key event with no content");
        return None;
    };
    Some(ReceivedToDevice {
        event_type,
        user_id: info.sender.to_string(),
        device_id: device_id.to_string(),
        content,
    })
}

/// Whether the owner of the device vouches for it, and is who they were.
pub const fn is_vouched_for(state: &VerificationState) -> bool {
    matches!(
        state,
        VerificationState::Verified
            | VerificationState::Unverified(VerificationLevel::UnverifiedIdentity)
    )
}

/// One call's call key events, from a [`CallKeyInbox`].
pub struct CallKeyFeed {
    pub events: UnboundedReceiver<ReceivedToDevice>,
    guard: FeedGuard,
}

impl std::fmt::Debug for CallKeyFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallKeyFeed").finish_non_exhaustive()
    }
}

/// Keeps a [`CallKeyFeed`] fed while it is held.
pub struct FeedGuard {
    id: u64,
    inbox: CallKeyInbox,
}

impl Drop for FeedGuard {
    fn drop(&mut self) {
        self.inbox
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .subscribers
            .retain(|subscriber| subscriber.id != self.id);
    }
}

impl std::fmt::Debug for FeedGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FeedGuard").finish_non_exhaustive()
    }
}

impl CallKeyFeed {
    /// The event stream and the guard that keeps it fed, for a holder that stores them apart.
    #[must_use]
    pub fn into_parts(self) -> (UnboundedReceiver<ReceivedToDevice>, FeedGuard) {
        (self.events, self.guard)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    fn key(room_id: &str, index: usize) -> ReceivedToDevice {
        ReceivedToDevice {
            event_type: EVENT_TYPE.to_owned(),
            user_id: "@alice:example.org".to_owned(),
            device_id: "4L1C3".to_owned(),
            content: serde_json::json!({"room_id": room_id, "media_key": {"index": index}}),
        }
    }

    #[test]
    fn a_device_nobody_vouches_for_is_told_apart() {
        use VerificationLevel::{UnsignedDevice, UnverifiedIdentity, VerificationViolation};
        assert!(is_vouched_for(&VerificationState::Verified));
        for (level, vouched) in [
            (UnverifiedIdentity, true),
            (UnsignedDevice, false),
            (VerificationViolation, false),
        ] {
            let state = VerificationState::Unverified(level);
            assert_eq!(is_vouched_for(&state), vouched, "{state:?}");
        }
    }

    #[test]
    fn the_backlog_keeps_only_the_newest_events() {
        let mut shared = Shared::default();
        for index in 0..=BACKLOG_LIMIT {
            shared.receive(key("!call:example.org", index));
        }

        let (_, mut events) = shared.subscribe("!call:example.org");

        let first = events.try_recv().expect("kept");
        assert_eq!(
            first.content["media_key"]["index"], 1,
            "the oldest was let go"
        );
        let mut kept = 1;
        while events.try_recv().is_ok() {
            kept += 1;
        }
        assert_eq!(kept, BACKLOG_LIMIT);
    }

    #[test]
    fn one_senders_events_do_not_crowd_out_anothers() {
        let mut shared = Shared::default();
        shared.receive(key("!call:example.org", 0));
        for index in 0..BACKLOG_LIMIT * 2 {
            let mut many = key("!other:example.org", index);
            many.user_id = "@bob:example.org".to_owned();
            many.device_id = format!("BOB{index}");
            shared.receive(many);
        }

        assert_eq!(shared.backlog.len(), BACKLOG_LIMIT);
        let (_, mut events) = shared.subscribe("!call:example.org");
        assert_eq!(
            events.try_recv().expect("kept").user_id,
            "@alice:example.org"
        );
    }

    #[test]
    fn word_of_a_watched_share_reaches_a_running_call_and_is_not_kept() {
        let mut shared = Shared::default();
        let watching = ReceivedToDevice {
            event_type: PeerWord::Watching.event_type(),
            content: PeerWord::Watching.content("!call:example.org", true),
            ..key("!call:example.org", 0)
        };
        let (_, mut running) = shared.subscribe("!call:example.org");
        shared.receive(watching.clone());
        assert_eq!(running.try_recv().unwrap(), watching);

        let (_, mut later) = shared.subscribe("!call:example.org");
        assert!(later.try_recv().is_err(), "a later call was told");
    }

    #[test]
    fn a_feed_gets_the_backlog_then_live_events_in_order() {
        let mut shared = Shared::default();
        shared.receive(key("!call:example.org", 0));
        let (_, mut events) = shared.subscribe("!call:example.org");
        shared.receive(key("!call:example.org", 1));

        assert_eq!(events.try_recv().unwrap().content["media_key"]["index"], 0);
        assert_eq!(events.try_recv().unwrap().content["media_key"]["index"], 1);
        assert!(events.try_recv().is_err());
    }
}
