//! Who in the call asks this user to mute, and asking somebody else (spec 021 B9).
//!
//! An ask is a word between devices, as [`super::peer_words`] sends. It never mutes anybody:
//! the user is shown who asks, and decides.

use std::collections::BTreeMap;
use std::time::Duration;

use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage};
use photon_platform::call_media::ParticipantId;

/// How long somebody whose ask was dismissed is not shown again, so nobody can nag.
pub const QUIET_FOR: Duration = Duration::from_mins(1);

/// The messages that ask `user_id` to mute: one to each of their devices in the call.
pub(super) fn ask(room_id: &str, user_id: &str, in_call: &[ParticipantId]) -> Vec<ToDeviceMessage> {
    in_call
        .iter()
        .filter(|participant| participant.user_id == user_id)
        .map(|participant| ToDeviceMessage {
            event_type: PeerWord::AsksToMute.event_type(),
            user_id: participant.user_id.clone(),
            device_id: participant.device_id.clone(),
            content: PeerWord::AsksToMute.content(room_id, true),
        })
        .collect()
}

/// The people who ask this user to mute.
#[derive(Debug, Default)]
pub struct MuteAsks {
    /// User ids, the first to ask first.
    asking: Vec<String>,
    /// Whose asks are not shown until when.
    quiet: BTreeMap<String, Duration>,
}

impl MuteAsks {
    /// Takes in an ask at `now`; `true` when it is one more to show. Dropped are those of
    /// anybody not in the call, or dismissed a moment ago.
    pub fn heard(
        &mut self,
        event: &ReceivedToDevice,
        in_call: &[ParticipantId],
        now: Duration,
    ) -> bool {
        self.quiet.retain(|_, until| *until > now);
        let known = in_call.iter().any(|participant| {
            participant.user_id == event.user_id && participant.device_id == event.device_id
        });
        if !known || PeerWord::AsksToMute.holds(&event.content) != Some(true) {
            tracing::warn!(known, "dropped an ask to mute");
            return false;
        }
        if self.quiet.contains_key(&event.user_id) || self.asking.contains(&event.user_id) {
            return false;
        }
        self.asking.push(event.user_id.clone());
        true
    }

    /// The user said not now, at `now`.
    pub fn dismiss(&mut self, now: Duration) {
        let until = now.saturating_add(QUIET_FOR);
        for user in self.asking.drain(..) {
            self.quiet.insert(user, until);
        }
    }

    /// The microphone is off: there is nothing left to ask for.
    pub fn clear(&mut self) {
        self.asking.clear();
    }

    /// Who asks, of those still among `in_call`: user ids, the first to ask first.
    #[must_use]
    pub fn users(&self, in_call: &[ParticipantId]) -> Vec<String> {
        self.asking
            .iter()
            .filter(|user| in_call.iter().any(|participant| participant.user_id == **user))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "!call:example.org";
    const START: Duration = Duration::from_secs(1);

    fn who(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn from(who: &ParticipantId) -> ReceivedToDevice {
        ReceivedToDevice {
            event_type: PeerWord::AsksToMute.event_type(),
            user_id: who.user_id.clone(),
            device_id: who.device_id.clone(),
            content: PeerWord::AsksToMute.content(ROOM, true),
        }
    }

    #[test]
    fn every_device_of_the_person_is_asked_and_nobody_elses() {
        let call = [who("@bob:x", "PHONE"), who("@amy:x", "A"), who("@bob:x", "DESK")];
        let devices: Vec<_> = ask(ROOM, "@bob:x", &call)
            .into_iter()
            .map(|message| message.device_id)
            .collect();
        assert_eq!(devices, ["PHONE", "DESK"]);
    }

    #[test]
    fn each_person_shows_once_while_they_are_in_the_call() {
        let call = [who("@bob:x", "B"), who("@amy:x", "A")];
        let mut asks = MuteAsks::default();
        assert!(asks.heard(&from(&call[0]), &call, START));
        assert!(!asks.heard(&from(&call[0]), &call, START));
        assert!(asks.heard(&from(&call[1]), &call, START));
        assert_eq!(asks.users(&call), ["@bob:x", "@amy:x"]);
        assert_eq!(asks.users(&call[1..]), ["@amy:x"]);
    }

    #[test]
    fn a_dismissed_person_is_not_shown_again_for_a_while() {
        let call = [who("@bob:x", "B")];
        let mut asks = MuteAsks::default();
        asks.heard(&from(&call[0]), &call, START);
        asks.dismiss(START);
        assert!(asks.users(&call).is_empty());
        let later = START.saturating_add(QUIET_FOR);
        let just_before = later.saturating_sub(Duration::from_millis(1));
        assert!(!asks.heard(&from(&call[0]), &call, just_before));
        assert!(asks.heard(&from(&call[0]), &call, later));
    }

    #[test]
    fn muting_ends_the_asks_and_a_new_one_shows_at_once() {
        let call = [who("@bob:x", "B")];
        let mut asks = MuteAsks::default();
        asks.heard(&from(&call[0]), &call, START);
        asks.clear();
        assert!(asks.users(&call).is_empty());
        assert!(asks.heard(&from(&call[0]), &call, START));
    }

    #[test]
    fn a_stranger_and_a_malformed_ask_are_dropped() {
        let bob = who("@bob:x", "B");
        let mut asks = MuteAsks::default();
        assert!(!asks.heard(&from(&bob), &[who("@bob:x", "OTHER")], START));
        let mut malformed = from(&bob);
        malformed.content = serde_json::Value::Null;
        assert!(!asks.heard(&malformed, &[bob], START));
    }
}
