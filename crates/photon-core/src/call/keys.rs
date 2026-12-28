//! The `MatrixRTC` key exchange of one call: our frame key, who gets it, and what to do with the
//! keys that arrive (contract section 4).
//!
//! Keys are secrets held in memory only. This module never logs, formats or stores key bytes: it
//! logs indices and counts, and hands bytes to the media session and nowhere else. A key is sent
//! only through the [`ToDevicePort`], which Olm-encrypts to one user and device from the room's
//! call membership.
//!
//! Decided overnight, review: the exchange is driven from the call task's own loop, not a task of
//! its own. A second task would need a second owner and a way to stop it with the call; the loop
//! already wakes for every event the exchange cares about. Only the sending itself runs beside
//! the loop ([`super::key_delivery`]).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use photon_matrixrtc::keys::{
    CallKey, CallKeyRing, EVENT_TYPE, KeySend, KeySource, Recipient, key_content,
};
use photon_matrixrtc::quick_keys;
use photon_matrixrtc::quick_keys::QuickKeys;
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_matrixrtc::to_device::{
    ReceivedToDevice, ToDeviceBatch, ToDeviceError, ToDeviceMessage, ToDevicePort,
};
use photon_platform::BoxFuture;
use photon_platform::call_media::{CallMediaBackend, FrameKey, ParticipantId};
use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::future::{Either, select};

use super::key_delivery::KeySent;
use super::session::{CallSession, CallSessionError, MembershipPort};

pub use crate::runtime::KeyClock;

/// Everything one call needs to exchange keys.
pub struct KeyExchange<T> {
    /// Sends one Olm-encrypted to-device message. Shared with what tells sharers who watches.
    pub port: Arc<T>,
    /// Decrypted `io.element.call.encryption_keys` events addressed to this device.
    pub incoming: UnboundedReceiver<ReceivedToDevice>,
    /// Holds our key, rotation state and what peers sent us.
    pub ring: CallKeyRing<Box<dyn KeySource>>,
    /// This device, whose frame key the media session needs too.
    pub own: ParticipantId,
    pub clock: Arc<dyn KeyClock>,
    /// Keeps the feed's source registered for as long as the call lasts.
    pub hold: Option<photon_platform::BoxAny>,
}

impl<T> KeyExchange<T> {
    /// Splits off the feed, so the call loop can wait on it while the rest is in use. The keys
    /// to send go on `queue`.
    #[must_use]
    pub fn split(
        self,
        queue: UnboundedSender<KeySend>,
    ) -> (UnboundedReceiver<ReceivedToDevice>, KeyState) {
        let Self {
            port: _,
            incoming,
            ring,
            own,
            clock,
            hold,
        } = self;
        let mut ring = ring;
        let quick = QuickKeys::new(ring.room_id(), recipient(&own));
        ring.send_beside(quick_keys::field(), quick.public());
        (
            incoming,
            KeyState {
                queue,
                ring,
                own,
                clock,
                in_call: Vec::new(),
                holders: Vec::new(),
                everyone: Vec::new(),
                sends: true,
                last_sent_ms: None,
                held_back: None,
                rotate_again: false,
                outside: VecDeque::new(),
                quick,
                words: Vec::new(),
                told: BTreeMap::new(),
                to_tell: Vec::new(),
                tell_at_ms: None,
                answered: Vec::new(),
                never_came: BTreeSet::new(),
                _hold: hold,
            },
        )
    }
}

/// What a device that sends nothing in a large call has not handed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HeldBack {
    /// Its key, to people who came.
    Key,
    /// A new key to everybody, as somebody has the one in use who may not have what is sent next.
    NewKey,
}

/// A device that asked for our keys and was sent them.
#[derive(Debug)]
struct Answered {
    who: ParticipantId,
    at_ms: u64,
    /// The keys it was sent, until it is seen to have joined.
    indices: Vec<u8>,
    /// Whether it was in the call at any time since.
    came: bool,
}

/// The exchange without its feed.
pub struct KeyState {
    /// Takes the keys to send. What sends them runs beside the call.
    queue: UnboundedSender<KeySend>,
    ring: CallKeyRing<Box<dyn KeySource>>,
    own: ParticipantId,
    clock: Arc<dyn KeyClock>,
    /// Who is in the call. Only their keys reach the media session.
    in_call: Vec<ParticipantId>,
    /// Whom our keys were last sent to, or are being sent to.
    holders: Vec<ParticipantId>,
    /// Who should hold our keys once we send something. Only while they are held back does this
    /// differ from `holders`.
    everyone: Vec<ParticipantId>,
    /// Whether this device sends sound or a picture, as last heard.
    sends: bool,
    /// When it last did.
    last_sent_ms: Option<u64>,
    /// What people have to be sent before this device sends anything again.
    held_back: Option<HeldBack>,
    /// Somebody who was sent the key that waits for its switch has left, so one more has to
    /// follow it.
    rotate_again: bool,
    /// Who sent us a key but is not in the call, oldest first: a key can outrun the membership
    /// of the device that sent it, and a membership can lapse and come back without its keys
    /// being sent again. At most [`MAX_OUTSIDE`].
    outside: VecDeque<ParticipantId>,
    /// Seals our keys so that they can go over the media server, and opens theirs.
    quick: QuickKeys,
    /// What is to go to everybody over the media server.
    words: Vec<Vec<u8>>,
    /// When each device was last told our public key.
    told: BTreeMap<Recipient, u64>,
    /// Who is to be told it.
    to_tell: Vec<Recipient>,
    /// And when.
    tell_at_ms: Option<u64>,
    /// Who was sent our keys because they asked, of late.
    answered: Vec<Answered>,
    /// The users who asked and never came: they have to be seen in the call first from now on.
    never_came: BTreeSet<String>,
    _hold: Option<photon_platform::BoxAny>,
}

/// Most devices outside the call whose keys are kept in case they join. Anybody who can send
/// this device a message can send it a key, so there has to be a limit.
const MAX_OUTSIDE: usize = 256;

/// With more others than this in the call, a device that sends nothing keeps its key to itself.
/// Were everybody to hand one out, each person who comes or goes would cost a message for every
/// pair of people in the call.
pub(super) const HOLD_BACK_ABOVE: usize = 20;

/// How long a device that asked for a key may take to be seen in the call. After that everybody
/// else gets a new key. Nor is a device answered more than once in this time.
const COMES_WITHIN_MS: u64 = 30_000;

/// The time over which everybody who was sent a key spreads what they answer.
const TELL_WITHIN_MS: u64 = 3_000;

/// How long nobody is told our public key a second time.
const TELL_AGAIN_MS: u64 = 30_000;

/// How long after it last sent something a device still hands its key out as if it did. Whoever
/// speaks now and then is so heard from the first word, which a new key would come too late for.
const STILL_SENDS_MS: u64 = 120_000;

/// Longest the send of one message may take before it counts as failed.
///
/// Decided overnight, review: 10 s. An encrypted send can need a one-time-key claim first, so
/// it is two requests on a slow homeserver.
const SEND_TIMEOUT_MS: u64 = 10_000;

/// The same for a message to many devices. Our homeserver asks the others for one-time keys and
/// waits 10 s for one that is down. Given up before that answer, the send would learn nothing of
/// which homeserver it was, and the next try would wait for it again with everybody else's keys.
const BATCH_TIMEOUT_MS: u64 = 30_000;

/// A [`ToDevicePort`] that gives a send up after [`SEND_TIMEOUT_MS`] or [`BATCH_TIMEOUT_MS`] on
/// the call's clock.
pub(super) struct Timed<'a, T> {
    port: &'a T,
    clock: &'a dyn KeyClock,
}

impl<'a, T> Timed<'a, T> {
    pub(super) const fn new(port: &'a T, clock: &'a dyn KeyClock) -> Self {
        Self { port, clock }
    }
}

impl<T: ToDevicePort> ToDevicePort for Timed<'_, T> {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        within(self.clock.sleep(SEND_TIMEOUT_MS), self.port.send(message)).await
    }

    async fn send_batch(&self, batch: ToDeviceBatch) -> Result<Vec<Recipient>, ToDeviceError> {
        within(
            self.clock.sleep(BATCH_TIMEOUT_MS),
            self.port.send_batch(batch),
        )
        .await
    }
}

async fn within<R>(
    limit: BoxFuture<'static, ()>,
    attempt: impl Future<Output = Result<R, ToDeviceError>>,
) -> Result<R, ToDeviceError> {
    match select(std::pin::pin!(attempt), limit).await {
        Either::Left((outcome, _)) => outcome,
        Either::Right(((), _)) => Err(ToDeviceError {
            reason: "the send timed out".to_owned(),
        }),
    }
}

fn recipient(participant: &ParticipantId) -> Recipient {
    Recipient::new(&participant.user_id, &participant.device_id)
}

impl KeyState {
    /// Tags the exchange with the call it belongs to, for its spans.
    pub fn tag(&mut self, call_id: photon_types::CorrelationId) {
        self.ring.set_call_id(call_id);
    }

    /// Hands our current key to `session` before it joins, so the join installs it between
    /// the SFU connect and the first publish.
    pub fn seed_own<M, G, S>(&self, session: &CallSession<M, G, S>)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let index = self.ring.current_index();
        let Some(key) = self.ring.own_key(index) else {
            tracing::warn!(
                index,
                "no own call key at this index; the call starts unkeyed"
            );
            return;
        };
        session.set_initial_frame_key(
            self.own.clone(),
            index,
            FrameKey::new(key.expose_bytes().to_vec()),
        );
    }

    fn install_own_at<M, G, S>(&self, session: &CallSession<M, G, S>, index: u8)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let Some(key) = self.ring.own_key(index) else {
            tracing::warn!(
                index,
                "no own call key at this index; media keeps its old key"
            );
            return;
        };
        let frame_key = FrameKey::new(key.expose_bytes().to_vec());
        match session.set_frame_key(self.own.clone(), index, frame_key.clone()) {
            Ok(()) => {}
            // The call is reconnecting. The key is there before anything is sent again.
            Err(CallSessionError::KeyNotConnected { .. }) => {
                session.set_initial_frame_key(self.own.clone(), index, frame_key);
            }
            Err(error) => {
                tracing::warn!(index, %error, "installing our call key on the media session failed");
            }
        }
    }

    /// The call now has `now_in_call` in it, besides us. Newcomers' keys that arrived before they
    /// did start working, and those of whoever left stop.
    pub fn follow_participants<M, G, S>(
        &mut self,
        session: &CallSession<M, G, S>,
        now_in_call: &[ParticipantId],
    ) where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let before = std::mem::replace(&mut self.in_call, now_in_call.to_vec());
        for left in before.iter().filter(|who| !now_in_call.contains(who)) {
            session.forget_frame_keys(left);
            if self.ring.remote_keys_of(&recipient(left)).next().is_some() {
                self.keep_outside(left.clone());
            }
        }
        self.outside.retain(|who| !now_in_call.contains(who));
        for joined in now_in_call.iter().filter(|who| !before.contains(who)) {
            for (index, key) in self.ring.remote_keys_of(&recipient(joined)) {
                install(session, joined.clone(), index, key);
                tracing::info!(index, "installed the call key a peer sent before joining");
            }
        }
    }

    /// Remembers that `who`, not in the call, has keys in the ring; forgets the oldest such
    /// device's keys when there are too many.
    fn keep_outside(&mut self, who: ParticipantId) {
        self.outside.retain(|kept| *kept != who);
        self.outside.push_back(who);
        while self.outside.len() > MAX_OUTSIDE {
            if let Some(oldest) = self.outside.pop_front() {
                self.ring.forget(&recipient(&oldest));
            }
        }
    }

    /// The call's participants changed from `known` to `now_in_call`. Someone who left means a
    /// new key for everyone who remains, at most one per switch delay: when many leave close
    /// together, those after the first share the next one. Someone who joined gets the key we use
    /// now, and the rotated key too when a switch to it is still pending. A send that fails is
    /// kept and tried again by [`Self::retry_unsent`] for as long as its recipient stays in the
    /// call.
    pub fn participants_changed(
        &mut self,
        known: &[ParticipantId],
        now_in_call: &[ParticipantId],
    ) {
        self.participants_let_in(known, now_in_call, &[]);
    }

    /// As [`Self::participants_changed`], where the joiners in `let_in` waited at the door of a locked call, where the media server may
    /// have handed them our media already. They get a new key, like everyone, and never the one
    /// of that time.
    pub fn participants_let_in(
        &mut self,
        known: &[ParticipantId],
        now_in_call: &[ParticipantId],
        let_in: &[ParticipantId],
    ) {
        let left: Vec<&ParticipantId> = known
            .iter()
            .filter(|participant| !now_in_call.contains(participant))
            .collect();
        for participant in &left {
            self.ring.stop_sending_to(&recipient(participant));
            // What did not reach them yet never will, so nothing counts as sent.
            self.sent_when_asked(participant);
            let left = recipient(participant);
            self.quick.forget(&left);
            self.told.remove(&left);
            self.to_tell.retain(|who| *who != left);
        }
        for answered in &mut self.answered {
            answered.came |= now_in_call.contains(&answered.who);
        }
        self.everyone = now_in_call.to_vec();
        let hold_back = self.holds_back();
        if hold_back || self.held_back.is_some() {
            let stale = !let_in.is_empty()
                || self.holders.iter().any(|holder| !now_in_call.contains(holder));
            let owed = if stale { HeldBack::NewKey } else { HeldBack::Key };
            self.held_back = self.held_back.max(Some(owed));
            // A device that joined anew has lost what it was sent.
            self.holders
                .retain(|holder| now_in_call.contains(holder) && known.contains(holder));
            if !hold_back {
                self.hand_out();
            }
            return;
        }
        self.holders = now_in_call.to_vec();
        let newcomers: Vec<(ParticipantId, Vec<u8>)> = now_in_call
            .iter()
            .filter(|participant| !known.contains(participant))
            .map(|participant| (participant.clone(), self.sent_when_asked(participant)))
            .collect();
        let without = |index: u8| -> Vec<Recipient> {
            newcomers
                .iter()
                .filter(|(_, sent)| !sent.contains(&index))
                .map(|(participant, _)| recipient(participant))
                .collect()
        };
        let mut joined = without(self.ring.current_index());
        joined.retain(|joiner| !let_in.iter().any(|who| recipient(who) == *joiner));
        let current = self.ring.current_for(&joined);
        self.send(current);
        if let Some(index) = self.ring.pending_index() {
            // A joiner inside the switch delay of an earlier leave was not among those the
            // rotated key went to. Without it they lose our media at the switch. No media used
            // that key yet, so those who were let in may have it too.
            let pending = self.ring.pending_for(&without(index));
            self.send(pending);
            // Another key now would put the switch off, for as long as people go on leaving.
            self.rotate_again |= !left.is_empty();
        } else if !left.is_empty() || !let_in.is_empty() {
            // The joiners are among those the new key goes to.
            self.rotate();
        }
    }

    /// `who` says it has just joined and wants our keys. They are sent at once if this device
    /// hands its key out in a large call. The caller has seen that `who` may be in the call. In a
    /// small one the news that they joined is as fast. Whether they were sent.
    pub fn asked_by(&mut self, who: &ParticipantId) -> bool {
        let answers = self.everyone.len() > HOLD_BACK_ABOVE
            && self.held_back.is_none()
            && !self.holds_back()
            && !self.never_came.contains(&who.user_id)
            && !self.answered.iter().any(|answered| answered.who == *who);
        if !answers {
            return false;
        }
        let to = [recipient(who)];
        let current = self.ring.current_for(&to);
        self.send(current);
        let pending = self.ring.pending_for(&to);
        self.send(pending);
        self.answered.push(Answered {
            who: who.clone(),
            at_ms: self.clock.now_ms(),
            indices: [Some(self.ring.current_index()), self.ring.pending_index()]
                .into_iter()
                .flatten()
                .collect(),
            came: self.everyone.contains(who),
        });
        true
    }

    /// The keys `who` was sent when they asked, which count for one join only.
    fn sent_when_asked(&mut self, who: &ParticipantId) -> Vec<u8> {
        self.answered
            .iter_mut()
            .find(|answered| answered.who == *who)
            .map(|answered| std::mem::take(&mut answered.indices))
            .unwrap_or_default()
    }

    /// Makes a new key once somebody who was sent ours on asking has not come for a while.
    pub fn look_for_askers(&mut self) {
        let now_ms = self.clock.now_ms();
        let (recent, old): (Vec<_>, Vec<_>) = std::mem::take(&mut self.answered)
            .into_iter()
            .partition(|answered| now_ms.saturating_sub(answered.at_ms) < COMES_WITHIN_MS);
        self.answered = recent;
        let mut gone = false;
        for answered in old.into_iter().filter(|answered| !answered.came) {
            gone = true;
            self.ring.stop_sending_to(&recipient(&answered.who));
            self.never_came.insert(answered.who.user_id);
        }
        if !gone {
            return;
        }
        tracing::info!("somebody asked for the call key and did not join");
        if self.ring.pending_index().is_some() {
            self.rotate_again = true;
        } else if self.held_back.is_some() || self.holds_back() {
            self.held_back = Some(HeldBack::NewKey);
        } else {
            self.rotate();
        }
    }

    /// Whether the call is large and this device has sent nothing for a while.
    fn holds_back(&self) -> bool {
        let sent_lately = self.last_sent_ms.is_some_and(|last_ms| {
            self.clock.now_ms().saturating_sub(last_ms) < STILL_SENDS_MS
        });
        self.everyone.len() > HOLD_BACK_ABOVE && !self.sends && !sent_lately
    }

    /// This device sends sound or a picture now, or is about to, or it does not. In a large call
    /// only those who do hand out their keys. Say so before the first frame goes out: everybody
    /// is sent the key then, and a new one is in use at once if somebody has left with the old.
    pub fn follow_sending<M, G, S>(&mut self, session: &CallSession<M, G, S>, sends: bool)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if self.sending(sends) {
            self.switch_if_due(session);
        }
    }

    /// As [`Self::follow_sending`], but leaves the switch to a new key to [`Self::switch`].
    /// Whether keys were handed out.
    pub fn sending(&mut self, sends: bool) -> bool {
        self.sends = sends;
        if !sends {
            return false;
        }
        self.last_sent_ms = Some(self.clock.now_ms());
        let hand_out = self.held_back.is_some();
        if hand_out {
            self.hand_out();
        }
        hand_out
    }

    /// Sends everybody in the call the key that was held back from them. Nothing was sent
    /// meanwhile, so a new key needs no delay before it is used.
    fn hand_out(&mut self) {
        let owed = self.held_back.take();
        let holders = std::mem::replace(&mut self.holders, self.everyone.clone());
        if owed == Some(HeldBack::NewKey) || self.rotate_again {
            self.rotate_again = false;
            let everyone: Vec<Recipient> = self.everyone.iter().map(recipient).collect();
            let next = self.ring.rotate_at_once(&everyone, self.clock.now_ms());
            self.send(next);
            return;
        }
        let without: Vec<Recipient> = self
            .everyone
            .iter()
            .filter(|participant| !holders.contains(participant))
            .map(recipient)
            .collect();
        let current = self.ring.current_for(&without);
        self.send(current);
        let pending = self.ring.pending_for(&without);
        self.send(pending);
    }

    /// Makes a new key for everyone in the call.
    fn rotate(&mut self) {
        let holders: Vec<Recipient> = self.holders.iter().map(recipient).collect();
        let next = self.ring.rotate_for(&holders, self.clock.now_ms());
        self.send(next);
    }

    fn send(&mut self, sends: Vec<KeySend>) {
        for send in sends {
            self.send_quickly(&send);
            if self.queue.unbounded_send(send).is_err() {
                tracing::warn!("nothing sends the call's keys any more");
            }
        }
    }

    /// Puts the key of `send` on its way over the media server as well, for those of its
    /// recipients who can open it.
    fn send_quickly(&mut self, send: &KeySend) {
        if self.everyone.len() <= HOLD_BACK_ABOVE {
            return;
        }
        if let Some(key) = self.ring.own_key(send.index) {
            let to = &send.batch.recipients;
            self.words.extend(self.quick.seal(send.index, key, to));
        }
    }

    /// Takes in how a key send went.
    pub fn sent(&mut self, sent: &KeySent) {
        self.ring
            .sent(&sent.send, &sent.outcome, self.clock.now_ms());
    }

    /// What is to go to everybody over the media server, which cannot open it.
    pub fn take_words(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.words)
    }

    /// Takes in what came over the media server: a key for this device, if it is one.
    pub fn heard_words<M, G, S>(&mut self, session: &CallSession<M, G, S>, words: &[u8])
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let Some((sender, index, key)) = self.quick.open(words) else {
            return;
        };
        tracing::info!(index, "a call key came over the media server");
        self.install_received(
            session,
            &ReceivedToDevice {
                event_type: EVENT_TYPE.to_owned(),
                content: key_content(self.ring.room_id(), &sender, index, &key),
                user_id: sender.user_id,
                device_id: sender.device_id,
            },
        );
    }

    /// Takes in the public key that `event` brings, with which its sender's keys can come, and
    /// ours go, over the media server ([`photon_matrixrtc::quick_keys`]).
    pub fn learn_public_key(&mut self, event: &ReceivedToDevice) {
        let sender = Recipient::new(&event.user_id, &event.device_id);
        if !self.quick.learn(&sender, &event.content) {
            tracing::debug!("a message brought no public key");
        }
    }

    /// Puts our public key in `message`, which goes to its recipients encrypted.
    pub fn introduce(&mut self, message: &mut ToDeviceBatch) {
        if let Some(fields) = message.content.as_object_mut() {
            fields.insert(quick_keys::field(), self.quick.public());
        }
        let now_ms = self.clock.now_ms();
        for who in &message.recipients {
            self.told.insert(who.clone(), now_ms);
        }
    }

    /// In a large call `sender`, whose key came through the homeserver, is told our public key,
    /// so that the next one need not. Everybody was sent that key at once, so each waits a while
    /// of their own, and tells all who sent one meanwhile.
    fn answer_with_public_key(&mut self, sender: Recipient) {
        let now_ms = self.clock.now_ms();
        let told_lately = self
            .told
            .get(&sender)
            .is_some_and(|told_ms| now_ms.saturating_sub(*told_ms) < TELL_AGAIN_MS);
        if self.everyone.len() <= HOLD_BACK_ABOVE || told_lately {
            return;
        }
        self.told.insert(sender.clone(), now_ms);
        self.to_tell.push(sender);
        if self.tell_at_ms.is_none() {
            // Without entropy all answer at once, which is slower and no worse.
            let wait_ms = getrandom::u64().unwrap_or_default() % TELL_WITHIN_MS;
            self.tell_at_ms = Some(now_ms.saturating_add(wait_ms));
        }
    }

    /// The message that brings our public key to those who are to have it, once it is due.
    pub fn tell_public_key(&mut self) -> Option<ToDeviceBatch> {
        self.tell_at_ms.take_if(|at_ms| *at_ms <= self.clock.now_ms())?;
        Some(ToDeviceBatch {
            event_type: quick_keys::event_type(),
            recipients: std::mem::take(&mut self.to_tell),
            content: self.quick.content(),
        })
    }

    /// Time left until the exchange next has timed work: the switch to a rotated key, the retry
    /// of a key send that failed, or telling others our public key. `None` with none scheduled,
    /// so an idle call sets no timer for its keys.
    #[must_use]
    pub fn timer_wait(&self) -> Option<Duration> {
        let at_ms = [
            self.ring.pending_switch_at_ms(),
            self.ring.retry_at_ms(),
            self.tell_at_ms,
        ]
        .into_iter()
        .flatten()
        .min()?;
        Some(Duration::from_millis(
            at_ms.saturating_sub(self.clock.now_ms()),
        ))
    }

    /// Sends again the keys whose send failed and whose back-off has passed. Without it one
    /// failed send (a device not known yet, a transport error) leaves that peer unable to
    /// decrypt our media for the rest of the call. Does nothing, and sends nothing, when no
    /// retry is due.
    pub fn retry_unsent(&mut self) {
        let due = self.ring.retries(self.clock.now_ms());
        self.send(due);
    }

    /// The call's monotonic time, for the session's reconnect back-off.
    #[must_use]
    pub fn now(&self) -> Duration {
        Duration::from_millis(self.clock.now_ms())
    }

    /// Waits out `wait`, as measured by the injected clock.
    #[must_use]
    pub fn wait(&self, wait: Duration) -> BoxFuture<'static, ()> {
        self.clock
            .sleep(u64::try_from(wait.as_millis()).unwrap_or(u64::MAX))
    }

    /// Switches our media to the rotated key if its delay has passed.
    pub fn switch_if_due<M, G, S>(&mut self, session: &CallSession<M, G, S>)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        if let Some(index) = self.switch() {
            self.install_own_at(session, index);
        }
    }

    /// Takes the rotated key into use if its delay has passed, and returns its index. Whoever
    /// left in the meantime has that key as well, so the next one goes out at once.
    pub fn switch(&mut self) -> Option<u8> {
        let index = self.ring.poll_switch(self.clock.now_ms())?;
        if std::mem::take(&mut self.rotate_again) {
            if self.holds_back() {
                self.held_back = Some(HeldBack::NewKey);
            } else {
                self.rotate();
            }
        }
        Some(index)
    }

    /// Takes in a key a peer sent through the homeserver, and their public key with it.
    pub fn received<M, G, S>(&mut self, session: &CallSession<M, G, S>, event: &ReceivedToDevice)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let sender = Recipient::new(&event.user_id, &event.device_id);
        let had = |ring: &CallKeyRing<_>| ring.remote_keys_of(&sender).count();
        let before = had(&self.ring);
        self.install_received(session, event);
        let known = self.quick.learn(&sender, &event.content);
        // One that is new did not come over the media server, so they may not know ours.
        if known && had(&self.ring) > before {
            self.answer_with_public_key(sender);
        }
    }

    /// Takes in a key a peer sent. It goes to the media session if they are in the call, and
    /// otherwise waits until they are.
    fn install_received<M, G, S>(&mut self, session: &CallSession<M, G, S>, event: &ReceivedToDevice)
    where
        M: CallMediaBackend,
        G: SfuGrantProvider,
        S: MembershipPort,
    {
        let sender = Recipient::new(&event.user_id, &event.device_id);
        match self
            .ring
            .receive(&event.event_type, &sender, &event.content)
        {
            Ok(received) => {
                let participant = ParticipantId {
                    user_id: event.user_id.clone(),
                    device_id: event.device_id.clone(),
                };
                if !self.in_call.contains(&participant) {
                    tracing::debug!(
                        index = received.index,
                        "kept a call key from a device not in the call"
                    );
                    self.keep_outside(participant);
                    return;
                }
                if let Some(key) = self.ring.remote_key(&sender, received.index) {
                    install(session, participant, received.index, key);
                    tracing::info!(index = received.index, "installed a peer call key");
                }
            }
            // A refused key is dropped. The error names what was wrong, never a key.
            Err(error) => tracing::warn!(%error, "refused a call key event"),
        }
    }
}

fn install<M, G, S>(
    session: &CallSession<M, G, S>,
    participant: ParticipantId,
    index: u8,
    key: &CallKey,
) where
    M: CallMediaBackend,
    G: SfuGrantProvider,
    S: MembershipPort,
{
    let frame_key = FrameKey::new(key.expose_bytes().to_vec());
    if let Err(error) = session.set_frame_key(participant, index, frame_key) {
        tracing::warn!(index, %error, "installing a call key on the media session failed");
    }
}
