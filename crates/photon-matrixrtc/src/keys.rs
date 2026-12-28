//! The call key ring: our frame keys, the keys other participants sent us, and the
//! `io.element.call.encryption_keys` to-device exchange (contract section 4, `A[87]`, `A[90]`).
//!
//! Keys are secrets held in memory only. They are never persisted and never logged: a
//! [`CallKey`] has no `Debug` or `Display` that shows bytes, it is zeroized on drop, and every
//! log line here carries key indices and counts only. Time is injected as `now_ms`, so the
//! rotation rules are pure. Decided overnight, review.

use std::collections::BTreeMap;
use std::fmt;

use base64::Engine as _;
use base64::alphabet;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use photon_types::CorrelationId;
use rand::Rng as _;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::to_device::{ToDeviceBatch, ToDeviceError};

/// The to-device event type. Never `m.rtc.encryption_key` (research R15).
pub const EVENT_TYPE: &str = "io.element.call.encryption_keys";

/// Length of a key we generate: an AES-128 frame key, the size Element Call uses.
pub const KEY_LEN: usize = 16;

/// Longest key we accept from a peer. A bound, not a policy: it stops a hostile event from
/// making us hold a large buffer.
const MAX_REMOTE_KEY_LEN: usize = 64;

/// Delay between sending a new key and switching our media to it, so every remaining
/// participant has it before the first frame uses it.
///
/// Decided overnight, review: the capture is too short to show the delay (contract section 4,
/// "left open"), so this is Element Call's `useKeyDelay` default of 5000 ms in
/// `matrix-js-sdk` `JoinSessionConfig`, recalled from memory and not re-checked against source.
pub const DEFAULT_KEY_SWITCH_DELAY_MS: u64 = 5_000;

/// Longest the switch to a new key is put off while the key is still on its way to somebody.
///
/// Switching sooner leaves them with sound and pictures they cannot open; waiting longer lets
/// whoever left open them for longer.
pub const SWITCH_HOLD_MS: u64 = 10_000;

/// How long a key takes from the homeserver to the devices it was sent to.
const ARRIVAL_MS: u64 = 1_000;

/// Wait before the first retry of a key send that failed. Each further failure doubles it, up
/// to [`RETRY_MAX_DELAY_MS`].
pub const RETRY_BASE_DELAY_MS: u64 = 1_000;

/// Longest wait between two tries of the same key send. A recipient that stays unreachable
/// costs one to-device request this often until they leave the call.
pub const RETRY_MAX_DELAY_MS: u64 = 30_000;

/// The wait after the `failures`-th failed try of one key send. Pure so the back-off is
/// testable.
#[must_use]
pub const fn retry_delay_ms(failures: u32) -> u64 {
    let doublings = failures.saturating_sub(1);
    // A shift past the width, or a product past `u64`, is far over the cap anyway.
    let factor = match 1_u64.checked_shl(doublings) {
        Some(factor) => factor,
        None => u64::MAX,
    };
    let delay = RETRY_BASE_DELAY_MS.saturating_mul(factor);
    if delay > RETRY_MAX_DELAY_MS {
        RETRY_MAX_DELAY_MS
    } else {
        delay
    }
}

/// Emits unpadded base64 (as Element Call does) and reads padded or unpadded.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// A frame key. Zeroized on drop; `Debug` hides the bytes; there is no `Display`.
#[derive(Clone)]
pub struct CallKey(Zeroizing<Vec<u8>>);

impl CallKey {
    /// Wraps raw key bytes.
    #[must_use]
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The bytes, for the frame cryptor. The one way out; callers must not log them.
    #[must_use]
    pub fn expose_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The wire form: unpadded base64.
    #[must_use]
    pub fn expose_base64(&self) -> Zeroizing<String> {
        Zeroizing::new(BASE64.encode(self.expose_bytes()))
    }

    /// Decodes the wire form.
    ///
    /// # Errors
    /// [`KeyError::BadBase64`] or [`KeyError::BadLength`].
    pub fn from_base64(text: &str) -> Result<Self, KeyError> {
        let bytes = Zeroizing::new(BASE64.decode(text).map_err(|_| KeyError::BadBase64)?);
        if bytes.is_empty() || bytes.len() > MAX_REMOTE_KEY_LEN {
            return Err(KeyError::BadLength { len: bytes.len() });
        }
        Ok(Self::from_bytes(bytes.to_vec()))
    }
}

impl fmt::Debug for CallKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CallKey(<{} bytes redacted>)", self.0.len())
    }
}

/// Where fresh key bytes come from. Tests supply a counter; production uses the OS CSPRNG.
pub trait KeySource: Send + Sync {
    fn generate(&mut self) -> CallKey;
}

impl<S: KeySource + ?Sized> KeySource for Box<S> {
    fn generate(&mut self) -> CallKey {
        (**self).generate()
    }
}

/// The OS CSPRNG.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeySource;

impl KeySource for OsKeySource {
    fn generate(&mut self) -> CallKey {
        let mut bytes = Zeroizing::new(vec![0_u8; KEY_LEN]);
        // `UnwrapErr` panics if the OS has no entropy, as `OsRng` did before rand 0.10.
        rand::rand_core::UnwrapErr(rand::rngs::SysRng).fill_bytes(&mut bytes);
        CallKey::from_bytes(bytes.to_vec())
    }
}

/// A call member's device, the unit keys are sent to and received from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Recipient {
    pub user_id: String,
    pub device_id: String,
}

impl Recipient {
    #[must_use]
    pub fn new(user_id: &str, device_id: &str) -> Self {
        Self {
            user_id: user_id.into(),
            device_id: device_id.into(),
        }
    }
}

/// Why a received key event was refused. Never carries key material.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("event type is not {EVENT_TYPE}")]
    WrongType,
    #[error("key event has no `{0}`")]
    MissingField(&'static str),
    #[error("key index is not an integer in 0..=255")]
    BadIndex,
    #[error("key is not valid base64")]
    BadBase64,
    #[error("key has an unusable length ({len} bytes)")]
    BadLength { len: usize },
    #[error("key event is for another room")]
    RoomMismatch,
    #[error("key event claims a member other than its sender device")]
    SenderMismatch,
}

/// A received key that was accepted: which participant and which index. No key bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedKey {
    pub sender: Recipient,
    pub index: u8,
}

/// What a key send achieved. Counts only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryReport {
    pub index: u8,
    pub sent: usize,
    pub failed: usize,
}

/// The wire content of one key (`A[87]`): `media_key` and `keys` carry the same value.
#[must_use]
pub fn key_content(room_id: &str, own: &Recipient, index: u8, key: &CallKey) -> Value {
    let member_id = format!("{}:{}", own.user_id, own.device_id);
    let key_text = key.expose_base64();
    json!({
        "room_id": room_id,
        "member_id": member_id,
        "media_key": {"index": index, "key": key_text.as_str()},
        "keys": {"index": index, "key": key_text.as_str()},
        "member": {"claimed_device_id": own.device_id, "id": member_id},
    })
}

/// Reads index and key from a received content. Prefers `media_key`, falls back to `keys`.
fn parse_key_object(content: &Value) -> Result<(u8, CallKey), KeyError> {
    let obj = content
        .get("media_key")
        .filter(|v| v.is_object())
        .or_else(|| content.get("keys").filter(|v| v.is_object()))
        .ok_or(KeyError::MissingField("media_key"))?;
    let index = obj
        .get("index")
        .ok_or(KeyError::MissingField("index"))?
        .as_u64()
        .and_then(|i| u8::try_from(i).ok())
        .ok_or(KeyError::BadIndex)?;
    let text = obj
        .get("key")
        .and_then(Value::as_str)
        .ok_or(KeyError::MissingField("key"))?;
    Ok((index, CallKey::from_base64(text)?))
}

/// Checks that the member an event names is the Olm-authenticated sender.
///
/// Decided overnight, review: two shapes are read. The captured one names `member_id`
/// (`user:device`), which must equal the sender. The one Element Call's widget sends names only
/// `member.claimed_device_id`, which must equal the sender's device; its `member.id` is an
/// opaque membership id and is not compared. An event naming neither is refused.
fn verify_claimed_sender(content: &Value, sender: &Recipient) -> Result<(), KeyError> {
    let member_id = content.get("member_id").and_then(Value::as_str);
    let device = content
        .get("member")
        .and_then(|member| member.get("claimed_device_id"))
        .and_then(Value::as_str);
    if member_id.is_none() && device.is_none() {
        return Err(KeyError::MissingField("member_id"));
    }
    let id_matches =
        member_id.is_none_or(|id| id == format!("{}:{}", sender.user_id, sender.device_id));
    let device_matches = device.is_none_or(|device| device == sender.device_id);
    if id_matches && device_matches {
        Ok(())
    } else {
        Err(KeyError::SenderMismatch)
    }
}

/// The homeserver a user id names.
fn server_of(user_id: &str) -> &str {
    user_id.split_once(':').map_or("", |(_, server)| server)
}

/// Whether a pending switch is due. Pure so the boundary is testable.
#[must_use]
pub const fn switch_due(switch_at_ms: u64, now_ms: u64) -> bool {
    now_ms >= switch_at_ms
}

#[derive(Debug, Clone, Copy)]
struct PendingSwitch {
    index: u8,
    at_ms: u64,
    /// When it happens even if the key is still on its way.
    latest_ms: u64,
}

/// A key send that failed and is tried again: how often it has failed and when the next try is
/// due.
#[derive(Debug, Clone, Copy)]
struct Unsent {
    failures: u32,
    at_ms: u64,
}

/// A key send whose outcome is not known yet.
#[derive(Debug, Clone, Copy)]
struct Out {
    send: u64,
    failures: u32,
}

/// One key for some devices, ready to be sent. The ring wants to hear how it went, through
/// [`CallKeyRing::sent`], so that whoever missed it is tried again.
#[derive(Debug, Clone, PartialEq)]
pub struct KeySend {
    /// Tells this send apart from every other of the same ring.
    pub id: u64,
    pub index: u8,
    pub batch: ToDeviceBatch,
    /// Names the call and the key. Send the batch inside it, so that whatever is logged on the
    /// way says which call it was for.
    pub span: tracing::Span,
}

/// Our keys by index, the keys of everyone else, and the rotation state.
pub struct CallKeyRing<S: KeySource = OsKeySource> {
    room_id: String,
    own: Recipient,
    /// What goes with every key we send, beside the key.
    beside: Option<(String, Value)>,
    source: S,
    switch_delay_ms: u64,
    own_keys: BTreeMap<u8, CallKey>,
    current_index: u8,
    pending: Option<PendingSwitch>,
    remote_keys: BTreeMap<Recipient, BTreeMap<u8, CallKey>>,
    /// Key sends that failed, by recipient and key index, waiting for their next try.
    unsent: BTreeMap<(Recipient, u8), Unsent>,
    /// The last send of a key to a recipient that is still out, and how often it failed before.
    out: BTreeMap<(Recipient, u8), Out>,
    next_send: u64,
    call_id: Option<CorrelationId>,
}

impl<S: KeySource> fmt::Debug for CallKeyRing<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallKeyRing")
            .field("own_indices", &self.own_keys.keys().collect::<Vec<_>>())
            .field("current_index", &self.current_index)
            .field("remote_participants", &self.remote_keys.len())
            .field("unsent", &self.unsent.len())
            .finish_non_exhaustive()
    }
}

impl<S: KeySource> CallKeyRing<S> {
    /// A ring with one fresh key at index 0, already in use.
    pub fn new(
        room_id: &str,
        own_user_id: &str,
        own_device_id: &str,
        mut source: S,
        switch_delay_ms: u64,
    ) -> Self {
        let first = source.generate();
        Self {
            room_id: room_id.into(),
            own: Recipient::new(own_user_id, own_device_id),
            beside: None,
            source,
            switch_delay_ms,
            own_keys: BTreeMap::from([(0, first)]),
            current_index: 0,
            pending: None,
            remote_keys: BTreeMap::new(),
            unsent: BTreeMap::new(),
            out: BTreeMap::new(),
            next_send: 0,
            call_id: None,
        }
    }

    /// Tags this ring's key exchange with the call it belongs to.
    #[must_use]
    pub fn with_call_id(mut self, call_id: CorrelationId) -> Self {
        self.call_id = Some(call_id);
        self
    }

    /// Tags this ring's key exchange with the call it belongs to, after the fact.
    pub fn set_call_id(&mut self, call_id: CorrelationId) {
        self.call_id = Some(call_id);
    }

    /// The room of the call.
    #[must_use]
    pub fn room_id(&self) -> &str {
        &self.room_id
    }

    /// One of our own keys, for the media session. Callers must not log the bytes.
    #[must_use]
    pub fn own_key(&self, index: u8) -> Option<&CallKey> {
        self.own_keys.get(&index)
    }

    /// The index our media is encrypted with now.
    #[must_use]
    pub const fn current_index(&self) -> u8 {
        self.current_index
    }

    /// The key our media is encrypted with now.
    #[must_use]
    pub fn current_key(&self) -> Option<&CallKey> {
        self.own_keys.get(&self.current_index)
    }

    /// The index of a generated key we have not switched to yet.
    #[must_use]
    pub fn pending_index(&self) -> Option<u8> {
        self.pending.map(|p| p.index)
    }

    /// When the pending switch is due, in the caller's `now_ms` clock; `None` with no switch
    /// scheduled. A key still on its way to somebody puts it off, by [`SWITCH_HOLD_MS`] at most.
    #[must_use]
    pub fn pending_switch_at_ms(&self) -> Option<u64> {
        self.pending.map(|p| {
            if self.is_on_its_way(p.index) {
                p.latest_ms
            } else {
                p.at_ms
            }
        })
    }

    /// Whether key `index` is being sent to somebody for the first time. One that failed to
    /// reach them holds nothing up: it may never do.
    fn is_on_its_way(&self, index: u8) -> bool {
        self.out
            .iter()
            .any(|((_, sent), out)| *sent == index && out.failures == 0)
    }

    /// A key we hold for `sender`, for decrypting their frames.
    #[must_use]
    pub fn remote_key(&self, sender: &Recipient, index: u8) -> Option<&CallKey> {
        self.remote_keys.get(sender)?.get(&index)
    }

    /// How many remote participants we hold keys for.
    #[must_use]
    pub fn remote_participant_count(&self) -> usize {
        self.remote_keys.len()
    }

    /// Forgets everything a participant sent, and every key send to them still waiting for a
    /// retry.
    pub fn forget(&mut self, sender: &Recipient) {
        self.remote_keys.remove(sender);
        self.stop_sending_to(sender);
    }

    /// Gives up the sends still waiting to be tried again for `recipient`, who is not in the
    /// call any more, those that are out now too. What they sent us stays.
    pub fn stop_sending_to(&mut self, recipient: &Recipient) {
        self.unsent.retain(|(unsent, _), _| unsent != recipient);
        self.out.retain(|(out, _), _| out != recipient);
    }

    /// Every key `sender` gave us, by index.
    pub fn remote_keys_of(&self, sender: &Recipient) -> impl Iterator<Item = (u8, &CallKey)> {
        self.remote_keys
            .get(sender)
            .into_iter()
            .flatten()
            .map(|(index, key)| (*index, key))
    }

    /// How many key sends failed and still wait for a retry.
    #[must_use]
    pub fn unsent_count(&self) -> usize {
        self.unsent.len()
    }

    /// When the earliest retry of a failed key send is due, in the caller's `now_ms` clock;
    /// `None` with nothing to retry.
    #[must_use]
    pub fn retry_at_ms(&self) -> Option<u64> {
        self.unsent.values().map(|unsent| unsent.at_ms).min()
    }

    /// Every failed key send whose back-off has passed, to be tried again. One that fails again
    /// waits twice as long, up to [`RETRY_MAX_DELAY_MS`]. Sends of a key that is no longer in use
    /// or pending are dropped: a rotation has replaced it. Sends to someone who left were dropped
    /// by [`Self::stop_sending_to`]. The caller runs this from the timer it already has;
    /// [`Self::retry_at_ms`] says when.
    pub fn retries(&mut self, now_ms: u64) -> Vec<KeySend> {
        let (current, pending) = (self.current_index, self.pending_index());
        self.unsent
            .retain(|(_, index), _| *index == current || pending == Some(*index));
        let mut due = BTreeMap::<u8, Vec<Recipient>>::new();
        for ((recipient, index), unsent) in &self.unsent {
            if switch_due(unsent.at_ms, now_ms) {
                due.entry(*index).or_default().push(recipient.clone());
            }
        }
        due.into_iter()
            .flat_map(|(index, recipients)| self.prepare(index, &recipients))
            .collect()
    }

    /// Generates the next key after a leave and schedules the switch to it. The key is not used
    /// for media until [`Self::poll_switch`] fires. A second leave before the switch makes yet
    /// another key and restarts the delay, because the first new key already reached the
    /// participant who has just left.
    pub fn rotate(&mut self, now_ms: u64) -> u8 {
        let newest = self.pending.map_or(self.current_index, |p| p.index);
        let index = newest.wrapping_add(1);
        let key = self.source.generate();
        self.own_keys.insert(index, key);
        self.pending = Some(PendingSwitch {
            index,
            at_ms: now_ms.saturating_add(self.switch_delay_ms),
            latest_ms: now_ms
                .saturating_add(self.switch_delay_ms)
                .saturating_add(SWITCH_HOLD_MS),
        });
        tracing::info!(index, "call key rotated, switch scheduled");
        index
    }

    /// Switches media to the pending key once its delay has passed and it is on its way to
    /// nobody, see [`Self::pending_switch_at_ms`]. Returns the new index.
    pub fn poll_switch(&mut self, now_ms: u64) -> Option<u8> {
        let due_ms = self.pending_switch_at_ms()?;
        let p = self.pending.filter(|_| switch_due(due_ms, now_ms))?;
        self.pending = None;
        self.current_index = p.index;
        // Older keys stay: peers may still be sending frames under them for a moment.
        tracing::info!(index = p.index, "switched to rotated call key");
        Some(p.index)
    }

    /// The content that sends key `index` to someone.
    #[must_use]
    pub fn content_for(&self, index: u8) -> Option<Value> {
        let key = self.own_keys.get(&index)?;
        let mut content = key_content(&self.room_id, &self.own, index, key);
        if let (Some((name, value)), Some(fields)) = (&self.beside, content.as_object_mut()) {
            fields.insert(name.clone(), value.clone());
        }
        Some(content)
    }

    /// Puts `value` as `name` in the content of every key sent from now on. Other clients leave
    /// a field they do not know alone.
    pub fn send_beside(&mut self, name: String, value: Value) {
        self.beside = Some((name, value));
    }

    /// The current key for `joiners`, who just joined, and for nobody else.
    pub fn current_for(&mut self, joiners: &[Recipient]) -> Vec<KeySend> {
        self.prepare(self.current_index, joiners)
    }

    /// The rotated key that waits for its switch, for `joiners`, who joined in the meantime.
    /// Without it they hold only the key the switch is about to retire, and cannot decrypt our
    /// media from the switch until the next rotation. Empty with no switch pending, when the
    /// current key is all there is to send.
    pub fn pending_for(&mut self, joiners: &[Recipient]) -> Vec<KeySend> {
        self.pending_index()
            .map(|index| self.prepare(index, joiners))
            .unwrap_or_default()
    }

    /// A participant left: makes a new key for everyone who remains, and schedules the switch.
    /// The leaver is not in `remaining`.
    pub fn rotate_for(&mut self, remaining: &[Recipient], now_ms: u64) -> Vec<KeySend> {
        let index = self.rotate(now_ms);
        self.prepare(index, remaining)
    }

    /// As [`Self::rotate_for`], for media that is not being sent: the switch is due now, as no
    /// frame under the old key is on its way to anybody.
    pub fn rotate_at_once(&mut self, to: &[Recipient], now_ms: u64) -> Vec<KeySend> {
        let index = self.rotate(now_ms);
        self.pending = Some(PendingSwitch {
            index,
            at_ms: now_ms,
            latest_ms: now_ms,
        });
        self.prepare(index, to)
    }

    /// Key `index` for `to`, in one send for the people of our own homeserver and one for
    /// everybody else: the second can wait long for a homeserver that does not answer, and must
    /// not hold up the first.
    fn prepare(&mut self, index: u8, to: &[Recipient]) -> Vec<KeySend> {
        let Some(content) = self.content_for(index) else {
            let call_id = self.call_id.as_ref().map(tracing::field::display);
            tracing::warn!(call_id, index, "no own key at index, nothing sent");
            return Vec::new();
        };
        let ours = server_of(&self.own.user_id);
        let (near, far): (Vec<Recipient>, Vec<Recipient>) = to
            .iter()
            .cloned()
            .partition(|recipient| server_of(&recipient.user_id) == ours);
        std::iter::once(near)
            .chain(std::iter::once(far))
            .filter(|recipients| !recipients.is_empty())
            .map(|recipients| self.start_send(index, recipients, content.clone()))
            .collect()
    }

    fn start_send(&mut self, index: u8, recipients: Vec<Recipient>, content: Value) -> KeySend {
        let id = self.next_send;
        self.next_send = self.next_send.wrapping_add(1);
        for recipient in &recipients {
            let key = (recipient.clone(), index);
            let failures = self.unsent.remove(&key).map_or(0, |unsent| unsent.failures);
            self.out.insert(key, Out { send: id, failures });
        }
        let span = tracing::info_span!(
            "call_key.send",
            call_id = self.call_id.as_ref().map(tracing::field::display),
            key_index = index,
            recipients = recipients.len(),
        );
        KeySend {
            id,
            index,
            span,
            batch: ToDeviceBatch {
                event_type: EVENT_TYPE.into(),
                recipients,
                content,
            },
        }
    }

    /// `send` is over: `outcome` names the devices that did not get it, or is an error when
    /// nobody did. Each of them is kept for [`Self::retries`]: a device the SDK has not learned
    /// yet, or a transport error, would otherwise leave this peer without our key for the whole
    /// call. Someone who left since, or was sent the same key again, is not.
    pub fn sent(
        &mut self,
        send: &KeySend,
        outcome: &Result<Vec<Recipient>, ToDeviceError>,
        now_ms: u64,
    ) -> DeliveryReport {
        let index = send.index;
        let mut report = DeliveryReport {
            index,
            sent: 0,
            failed: 0,
        };
        for recipient in &send.batch.recipients {
            let missed = outcome
                .as_ref()
                .map_or(true, |missed| missed.contains(recipient));
            if missed {
                report.failed = report.failed.saturating_add(1);
            } else {
                report.sent = report.sent.saturating_add(1);
            }
            let key = (recipient.clone(), index);
            let Some(out) = self.out.get(&key).copied().filter(|out| out.send == send.id) else {
                continue;
            };
            self.out.remove(&key);
            if missed {
                let failures = out.failures.saturating_add(1);
                let at_ms = now_ms.saturating_add(retry_delay_ms(failures));
                self.unsent.insert(key, Unsent { failures, at_ms });
            }
        }
        self.leave_time_to_arrive(index, now_ms);
        let _said_of_the_send = send.span.enter();
        if report.failed > 0 {
            let error = outcome.as_ref().err().map(tracing::field::display);
            tracing::warn!(
                index,
                recipients = send.batch.recipients.len(),
                sent = report.sent,
                failed = report.failed,
                error,
                "a call key did not reach every device, will retry"
            );
        } else {
            tracing::info!(index, recipients = report.sent, "call key sent");
        }
        report
    }

    /// Key `index` was taken by the homeserver just now, which has yet to hand it on.
    fn leave_time_to_arrive(&mut self, index: u8, now_ms: u64) {
        if let Some(pending) = self.pending.as_mut().filter(|p| p.index == index) {
            let arrived_ms = now_ms.saturating_add(ARRIVAL_MS).min(pending.latest_ms);
            pending.at_ms = pending.at_ms.max(arrived_ms);
        }
    }

    /// Accepts one already-decrypted key event. `sender` comes from the Olm layer, so it is the
    /// authenticated device; the content's own claim must agree with it.
    ///
    /// # Errors
    /// A [`KeyError`] naming what is wrong with the event; nothing is stored then.
    #[tracing::instrument(
        name = "call_key.receive",
        skip_all,
        fields(
            call_id = self.call_id.as_ref().map(tracing::field::display),
            key_index = tracing::field::Empty,
        )
    )]
    pub fn receive(
        &mut self,
        event_type: &str,
        sender: &Recipient,
        content: &Value,
    ) -> Result<ReceivedKey, KeyError> {
        if event_type != EVENT_TYPE {
            return Err(KeyError::WrongType);
        }
        let room = content
            .get("room_id")
            .and_then(Value::as_str)
            .ok_or(KeyError::MissingField("room_id"))?;
        if room != self.room_id {
            return Err(KeyError::RoomMismatch);
        }
        verify_claimed_sender(content, sender)?;
        let (index, key) = parse_key_object(content)?;
        tracing::Span::current().record("key_index", index);
        self.remote_keys
            .entry(sender.clone())
            .or_default()
            .insert(index, key);
        tracing::info!(
            index,
            participants = self.remote_keys.len(),
            "call key received"
        );
        Ok(ReceivedKey {
            sender: sender.clone(),
            index,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn switch_due_is_inclusive_at_the_deadline() {
        assert!(!switch_due(100, 99));
        assert!(switch_due(100, 100));
        assert!(switch_due(100, 101));
    }

    #[test]
    fn debug_hides_key_bytes() {
        let key = CallKey::from_bytes(vec![0xAB; 16]);
        let shown = format!("{key:?}");
        assert!(!shown.contains("171") && !shown.contains("ab") && !shown.contains("AB"));
        assert!(shown.contains("redacted"));
    }

    #[test]
    fn base64_roundtrips_padded_and_unpadded() {
        let key = CallKey::from_bytes((0..16).collect());
        let text = key.expose_base64();
        assert!(!text.ends_with('='));
        let back = CallKey::from_base64(&text).unwrap();
        assert_eq!(back.expose_bytes(), key.expose_bytes());
        let padded = CallKey::from_base64(&format!("{}==", text.as_str())).unwrap();
        assert_eq!(padded.expose_bytes(), key.expose_bytes());
    }

    #[test]
    fn base64_rejects_empty_oversize_and_garbage() {
        assert_eq!(
            CallKey::from_base64("").unwrap_err(),
            KeyError::BadLength { len: 0 }
        );
        let big = BASE64.encode(vec![1_u8; MAX_REMOTE_KEY_LEN + 1]);
        assert_eq!(
            CallKey::from_base64(&big).unwrap_err(),
            KeyError::BadLength {
                len: MAX_REMOTE_KEY_LEN + 1
            }
        );
        let max = BASE64.encode(vec![1_u8; MAX_REMOTE_KEY_LEN]);
        assert!(CallKey::from_base64(&max).is_ok());
        assert_eq!(
            CallKey::from_base64("!!!").unwrap_err(),
            KeyError::BadBase64
        );
    }

    #[test]
    fn os_source_makes_distinct_keys_of_the_right_length() {
        let mut src = OsKeySource;
        let (a, b) = (src.generate(), src.generate());
        assert_eq!(a.expose_bytes().len(), KEY_LEN);
        assert_ne!(a.expose_bytes(), b.expose_bytes());
    }
}
