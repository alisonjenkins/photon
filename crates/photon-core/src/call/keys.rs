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
//! already wakes for every event the exchange cares about.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use photon_matrixrtc::keys::{CallKey, CallKeyRing, KeySource, Recipient};
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_matrixrtc::to_device::{
    ReceivedToDevice, ToDeviceError, ToDeviceMessage, ToDevicePort,
};
use photon_platform::BoxFuture;
use photon_platform::call_media::{CallMediaBackend, FrameKey, ParticipantId};
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::future::{Either, select};

use super::session::{CallSession, MembershipPort};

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
    /// Splits off the feed, so the call loop can wait on it while the rest is in use.
    #[must_use]
    pub fn split(self) -> (UnboundedReceiver<ReceivedToDevice>, KeyState<T>) {
        let Self {
            port,
            incoming,
            ring,
            own,
            clock,
            hold,
        } = self;
        (
            incoming,
            KeyState {
                port,
                ring,
                own,
                clock,
                in_call: Vec::new(),
                outside: VecDeque::new(),
                _hold: hold,
            },
        )
    }
}

/// The exchange without its feed.
pub struct KeyState<T> {
    port: Arc<T>,
    ring: CallKeyRing<Box<dyn KeySource>>,
    own: ParticipantId,
    clock: Arc<dyn KeyClock>,
    /// Who is in the call. Only their keys reach the media session.
    in_call: Vec<ParticipantId>,
    /// Who sent us a key but is not in the call, oldest first: a key can outrun the membership
    /// of the device that sent it, and a membership can lapse and come back without its keys
    /// being sent again. At most [`MAX_OUTSIDE`].
    outside: VecDeque<ParticipantId>,
    _hold: Option<photon_platform::BoxAny>,
}

/// Most devices outside the call whose keys are kept in case they join. Anybody who can send
/// this device a message can send it a key, so there has to be a limit.
const MAX_OUTSIDE: usize = 256;

/// Longest one key send may take before it counts as failed. The sends run on the call's own
/// loop, one after another, so a request the homeserver never answers would otherwise stop the
/// call from hearing anything else: no control request, no key, no reconnect.
///
/// Decided overnight, review: 10 s. An encrypted send can need a one-time-key claim first, so
/// it is two requests on a slow homeserver; a send given up here is retried like any other.
const SEND_TIMEOUT_MS: u64 = 10_000;

/// A [`ToDevicePort`] that gives a send up after [`SEND_TIMEOUT_MS`] on the call's clock.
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
        let attempt = std::pin::pin!(self.port.send(message));
        match select(attempt, self.clock.sleep(SEND_TIMEOUT_MS)).await {
            Either::Left((outcome, _)) => outcome,
            Either::Right(((), _)) => Err(ToDeviceError {
                reason: "the send timed out".to_owned(),
            }),
        }
    }
}

fn recipient(participant: &ParticipantId) -> Recipient {
    Recipient::new(&participant.user_id, &participant.device_id)
}

impl<T: ToDevicePort> KeyState<T> {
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
        install(session, self.own.clone(), index, key);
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
    /// new key for everyone who remains; someone who joined gets the key we use now, and the
    /// rotated key too when a switch to it is still pending. A send that fails is kept and tried
    /// again by [`Self::retry_unsent`] for as long as its recipient stays in the call.
    pub async fn participants_changed(
        &mut self,
        known: &[ParticipantId],
        now_in_call: &[ParticipantId],
    ) {
        self.participants_let_in(known, now_in_call, &[]).await;
    }

    /// As [`Self::participants_changed`], where the joiners in `let_in` waited at the door of a locked call, where the media server may
    /// have handed them our media already. They get a new key, like everyone, and never the one
    /// of that time.
    pub async fn participants_let_in(
        &mut self,
        known: &[ParticipantId],
        now_in_call: &[ParticipantId],
        let_in: &[ParticipantId],
    ) {
        let left: Vec<&ParticipantId> = known
            .iter()
            .filter(|participant| !now_in_call.contains(participant))
            .collect();
        let joined: Vec<Recipient> = now_in_call
            .iter()
            .filter(|participant| !known.contains(participant) && !let_in.contains(participant))
            .map(recipient)
            .collect();
        for participant in &left {
            self.ring.stop_sending_to(&recipient(participant));
        }
        let port = Timed::new(&*self.port, &*self.clock);
        let rotated = !left.is_empty() || !let_in.is_empty();
        if rotated {
            let remaining: Vec<Recipient> = now_in_call.iter().map(recipient).collect();
            let now_ms = self.clock.now_ms();
            // Leavers first: the new key reaches a joiner too, then the joiner gets the current one.
            self.ring.rotate_and_send(&port, &remaining, now_ms).await;
        }
        for joiner in &joined {
            let now_ms = self.clock.now_ms();
            self.ring
                .send_current_to_joiner(&port, joiner, now_ms)
                .await;
            // A joiner inside the switch delay of an earlier leave was not among those the
            // rotated key went to. Without it they lose our media at the switch.
            if !rotated {
                let now_ms = self.clock.now_ms();
                self.ring
                    .send_pending_to_joiner(&port, joiner, now_ms)
                    .await;
            }
        }
    }

    /// Time left until the exchange next has timed work: the switch to a rotated key or the
    /// retry of a key send that failed. `None` with neither scheduled, so an idle call sets no
    /// timer for its keys.
    #[must_use]
    pub fn timer_wait(&self) -> Option<Duration> {
        let at_ms = [self.ring.pending_switch_at_ms(), self.ring.retry_at_ms()]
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
    pub async fn retry_unsent(&mut self) {
        let now_ms = self.clock.now_ms();
        if self.ring.retry_at_ms().is_some_and(|at_ms| at_ms <= now_ms) {
            let port = Timed::new(&*self.port, &*self.clock);
            self.ring.retry_unsent(&port, now_ms).await;
        }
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
        if let Some(index) = self.ring.poll_switch(self.clock.now_ms()) {
            self.install_own_at(session, index);
        }
    }

    /// Takes in a key a peer sent. It goes to the media session if they are in the call, and
    /// otherwise waits until they are.
    pub fn received<M, G, S>(&mut self, session: &CallSession<M, G, S>, event: &ReceivedToDevice)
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
