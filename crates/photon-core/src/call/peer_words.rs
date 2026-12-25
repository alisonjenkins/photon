//! What the devices in a call say of themselves: that they watch a screen share, or are
//! deafened. Tells the others what holds for this one, and keeps what they said.
//!
//! The word goes as an Olm-encrypted message straight to the device it is for
//! ([`photon_matrixrtc::peer_word`]), so neither the room nor the homeserver learns it. It is
//! sent beside the call's own loop: a slow homeserver must not hold up a call control for a
//! courtesy.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage, ToDevicePort};
use photon_platform::call_media::ParticipantId;
use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;

use super::keys::{KeyClock, Timed};

/// How often one message is tried before it is given up.
const ATTEMPTS: u32 = 3;
/// The wait after a failed try.
const RETRY_AFTER_MS: u64 = 2_000;
/// How many devices' words are kept at most, so that strangers cannot fill the memory.
const KEPT: usize = 1_024;

/// A device in the call, as an ordered key.
type Device = (String, String);

fn device(participant: &ParticipantId) -> Device {
    (participant.user_id.clone(), participant.device_id.clone())
}

/// The devices this one has told that a word holds for it.
#[derive(Debug)]
pub struct Told {
    word: PeerWord,
    devices: BTreeSet<Device>,
    /// They may have forgotten: each is told again.
    again: bool,
}

impl Told {
    /// Nobody told `word` yet.
    #[must_use]
    pub const fn new(word: PeerWord) -> Self {
        Self {
            word,
            devices: BTreeSet::new(),
            again: false,
        }
    }

    /// The messages that bring the others up to date, now that the word holds towards `now`
    /// and `in_call` are the devices in the call. A device that left is told nothing.
    pub fn update(
        &mut self,
        room_id: &str,
        now: &[ParticipantId],
        in_call: &[ParticipantId],
    ) -> Vec<ToDeviceMessage> {
        let again = std::mem::take(&mut self.again);
        if self.devices.is_empty() && now.is_empty() {
            return Vec::new();
        }
        let present: BTreeSet<Device> = in_call.iter().map(device).collect();
        let now: BTreeSet<Device> = now
            .iter()
            .map(device)
            .filter(|other| present.contains(other))
            .collect();
        let stopped = self
            .devices
            .difference(&now)
            .filter(|other| present.contains(*other));
        let started = now
            .iter()
            .filter(|other| again || !self.devices.contains(*other));
        let messages = stopped
            .map(|other| self.message(room_id, other, false))
            .chain(started.map(|other| self.message(room_id, other, true)))
            .collect();
        self.devices = now;
        messages
    }

    /// `participant` came back without what it was told.
    pub fn forget(&mut self, participant: &ParticipantId) {
        self.devices.remove(&device(participant));
    }

    /// This device lost the call: once back, the others take it for a new one.
    pub const fn tell_again(&mut self) {
        self.again = true;
    }

    fn message(&self, room_id: &str, (user_id, device_id): &Device, holds: bool) -> ToDeviceMessage {
        ToDeviceMessage {
            event_type: self.word.event_type(),
            user_id: user_id.clone(),
            device_id: device_id.clone(),
            content: self.word.content(room_id, holds),
        }
    }
}

/// The devices a word holds for, as they said themselves.
///
/// A word can overtake the news that its sender joined, so one from a device not in the call is
/// kept until the next reading of who is.
#[derive(Debug)]
pub struct Said {
    word: PeerWord,
    /// Each device, and whether it said so since the last reading of who is in the call.
    by: BTreeMap<Device, bool>,
}

impl Said {
    /// Nobody said `word` yet.
    #[must_use]
    pub const fn new(word: PeerWord) -> Self {
        Self {
            word,
            by: BTreeMap::new(),
        }
    }

    /// Takes in a message; `true` when it changed whom the word holds for. A malformed one is
    /// dropped.
    pub fn heard(&mut self, event: &ReceivedToDevice) -> bool {
        let sender = (event.user_id.clone(), event.device_id.clone());
        match self.word.holds(&event.content) {
            Some(false) => self.by.remove(&sender).is_some(),
            Some(true) if self.by.contains_key(&sender) || self.by.len() < KEPT => {
                self.by.insert(sender, true).is_none()
            }
            holds => {
                tracing::warn!(word = ?self.word, malformed = holds.is_none(), "dropped a word");
                false
            }
        }
    }

    /// Who is in the call was read: `in_call`, of whom `anew` came back as a new one. Drops
    /// what those who are gone or new had said before.
    pub fn read(&mut self, in_call: &[ParticipantId], anew: &[ParticipantId]) {
        let anew: BTreeSet<Device> = anew.iter().map(device).collect();
        let stay: BTreeSet<Device> = in_call
            .iter()
            .map(device)
            .filter(|known| !anew.contains(known))
            .collect();
        self.by
            .retain(|sender, fresh| std::mem::take(fresh) || stay.contains(sender));
    }

    /// Forgets everybody.
    pub fn clear(&mut self) {
        self.by.clear();
    }

    /// The people of `in_call` the word holds for on any of their devices: user ids, sorted.
    #[must_use]
    pub fn on_any_device(&self, in_call: &[ParticipantId]) -> Vec<String> {
        let mut users: Vec<String> = in_call
            .iter()
            .filter(|participant| self.by.contains_key(&device(participant)))
            .map(|participant| participant.user_id.clone())
            .collect();
        users.sort_unstable();
        users.dedup();
        users
    }

    /// The people of `in_call` the word holds for on every one of their devices: user ids,
    /// sorted.
    #[must_use]
    pub fn on_every_device(&self, in_call: &[ParticipantId]) -> Vec<String> {
        let mut users = self.on_any_device(in_call);
        users.retain(|user| {
            in_call
                .iter()
                .filter(|participant| participant.user_id == *user)
                .all(|participant| self.by.contains_key(&device(participant)))
        });
        users
    }
}

/// Sends each of `messages` in turn, trying a failed one again a few times, until the call
/// that queues them is over.
pub(super) async fn send_all<T: ToDevicePort>(
    port: Arc<T>,
    clock: Arc<dyn KeyClock>,
    mut messages: UnboundedReceiver<ToDeviceMessage>,
) {
    let port = Timed::new(&*port, &*clock);
    while let Some(message) = messages.next().await {
        for attempt in 1..=ATTEMPTS {
            match port.send(message.clone()).await {
                Ok(()) => break,
                Err(error) => {
                    tracing::warn!(attempt, %error, "telling a device in the call failed");
                }
            }
            if attempt < ATTEMPTS {
                clock.sleep(RETRY_AFTER_MS).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "!call:example.org";
    const WORD: PeerWord = PeerWord::Watching;

    fn who(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn told(messages: &[ToDeviceMessage]) -> Vec<(&str, Option<bool>)> {
        messages
            .iter()
            .map(|message| (message.device_id.as_str(), WORD.holds(&message.content)))
            .collect()
    }

    fn says(from: &ParticipantId, holds: bool) -> ReceivedToDevice {
        ReceivedToDevice {
            event_type: WORD.event_type(),
            user_id: from.user_id.clone(),
            device_id: from.device_id.clone(),
            content: WORD.content(ROOM, holds),
        }
    }

    #[test]
    fn a_device_is_told_once_when_the_word_holds_and_once_when_it_no_longer_does() {
        let (bob, amy) = (who("@bob:x", "B"), who("@amy:x", "A"));
        let call = [bob.clone(), amy];
        let mut sharers = Told::new(WORD);
        assert!(sharers.update(ROOM, &[], &call).is_empty());
        let watched = [bob];
        assert_eq!(told(&sharers.update(ROOM, &watched, &call)), [("B", Some(true))]);
        assert!(sharers.update(ROOM, &watched, &call).is_empty());
        assert_eq!(told(&sharers.update(ROOM, &[], &call)), [("B", Some(false))]);
        assert!(sharers.update(ROOM, &[], &call).is_empty());
    }

    #[test]
    fn a_device_that_left_is_told_nothing_and_told_anew_once_back() {
        let bob = [who("@bob:x", "B")];
        let mut sharers = Told::new(WORD);
        assert!(sharers.update(ROOM, &bob, &[]).is_empty());
        assert_eq!(sharers.update(ROOM, &bob, &bob).len(), 1);
        assert!(sharers.update(ROOM, &bob, &[]).is_empty());
        assert_eq!(told(&sharers.update(ROOM, &bob, &bob)), [("B", Some(true))]);
        // Gone and back between two looks at the call.
        sharers.forget(&bob[0]);
        assert_eq!(told(&sharers.update(ROOM, &bob, &bob)), [("B", Some(true))]);
    }

    #[test]
    fn after_a_lost_call_everybody_is_told_how_it_stands() {
        let amy = who("@amy:x", "A");
        let call = [who("@bob:x", "B"), amy.clone()];
        let mut deafened = Told::new(WORD);
        assert_eq!(deafened.update(ROOM, &call, &call).len(), 2);
        deafened.tell_again();
        let again = deafened.update(ROOM, &[amy], &call);
        assert_eq!(told(&again), [("B", Some(false)), ("A", Some(true))]);
        assert!(deafened.update(ROOM, &call[1..], &call).is_empty(), "only once");
    }

    #[test]
    fn a_person_on_two_devices_counts_on_any_or_on_every_one() {
        let (phone, desk) = (who("@bob:x", "PHONE"), who("@bob:x", "DESK"));
        let call = [phone.clone(), desk.clone()];
        let mut said = Said::new(WORD);
        assert!(said.heard(&says(&phone, true)));
        assert!(!said.heard(&says(&phone, true)), "already known");
        assert_eq!(said.on_any_device(&call), ["@bob:x"]);
        assert!(said.on_every_device(&call).is_empty());
        assert!(said.heard(&says(&desk, true)));
        assert_eq!(said.on_any_device(&call), ["@bob:x"]);
        assert_eq!(said.on_every_device(&call), ["@bob:x"]);
        assert!(said.heard(&says(&phone, false)));
        assert!(said.on_every_device(&call).is_empty());
        assert!(said.on_any_device(&[phone]).is_empty());
    }

    #[test]
    fn a_word_that_overtakes_its_senders_joining_waits_for_it() {
        let bob = [who("@bob:x", "B")];
        let mut said = Said::new(WORD);
        said.heard(&says(&bob[0], true));
        assert!(said.on_any_device(&[]).is_empty(), "a stranger is not shown");
        said.read(&bob, &[]);
        assert_eq!(said.on_any_device(&bob), ["@bob:x"]);
        said.read(&bob, &[]);
        assert_eq!(said.on_any_device(&bob), ["@bob:x"]);
    }

    #[test]
    fn what_someone_said_is_gone_with_them_and_when_they_come_back_as_new() {
        let bob = [who("@bob:x", "B")];
        let mut said = Said::new(WORD);
        for (in_call, anew) in [(&[][..], &[][..]), (&bob, &bob)] {
            said.heard(&says(&bob[0], true));
            said.read(&bob, &[]);
            said.read(in_call, anew);
            assert!(said.on_any_device(&bob).is_empty());
        }
    }

    #[test]
    fn a_malformed_message_and_strangers_without_end_are_dropped() {
        let bob = who("@bob:x", "B");
        let mut said = Said::new(WORD);
        let mut malformed = says(&bob, true);
        malformed.content = serde_json::Value::Null;
        assert!(!said.heard(&malformed));
        for stranger in 0..KEPT {
            assert!(said.heard(&says(&who("@eve:x", &stranger.to_string()), true)));
        }
        assert!(!said.heard(&says(&bob, true)));
        assert!(said.on_any_device(&[bob]).is_empty());
    }
}
