//! Taking somebody out of the call, and being taken out (spec 021 B9).
//!
//! It is a word between devices, as [`super::peer_words`] sends, and the device it goes to
//! leaves by itself once it has seen that the sender may remove its person from the room. A
//! client that does not know the word stays: whoever must not come back is removed from the
//! room itself.

use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage};
use photon_platform::call_media::ParticipantId;

/// The messages that take `user_id` out: one to each of their devices in the call.
pub(super) fn words(
    room_id: &str,
    user_id: &str,
    in_call: &[ParticipantId],
) -> Vec<ToDeviceMessage> {
    in_call
        .iter()
        .filter(|participant| participant.user_id == user_id)
        .map(|participant| ToDeviceMessage {
            event_type: PeerWord::TakesOut.event_type(),
            user_id: participant.user_id.clone(),
            device_id: participant.device_id.clone(),
            content: PeerWord::TakesOut.content(room_id, true),
        })
        .collect()
}

/// Whether `event` is the word, for the call in `room_id`, of a device `in_call`. Nothing says
/// yet that its person may.
pub(super) fn is_said(event: &ReceivedToDevice, room_id: &str, in_call: &[ParticipantId]) -> bool {
    let known = in_call.iter().any(|participant| {
        participant.user_id == event.user_id && participant.device_id == event.device_id
    });
    let this_call = event.content.get("room_id").and_then(|room| room.as_str()) == Some(room_id);
    let said = PeerWord::TakesOut.holds(&event.content) == Some(true);
    if !(known && this_call && said) {
        tracing::warn!(known, this_call, "dropped a word to leave the call");
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: &str = "!call:example.org";

    fn who(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn from(who: &ParticipantId, room_id: &str) -> ReceivedToDevice {
        ReceivedToDevice {
            event_type: PeerWord::TakesOut.event_type(),
            user_id: who.user_id.clone(),
            device_id: who.device_id.clone(),
            content: PeerWord::TakesOut.content(room_id, true),
        }
    }

    #[test]
    fn it_goes_to_every_device_of_the_person_and_to_nobody_else() {
        let call = [
            who("@bob:x", "PHONE"),
            who("@amy:x", "A"),
            who("@bob:x", "DESK"),
        ];
        let devices: Vec<_> = words(ROOM, "@bob:x", &call)
            .into_iter()
            .map(|message| message.device_id)
            .collect();
        assert_eq!(devices, ["PHONE", "DESK"]);
    }

    #[test]
    fn it_counts_from_a_device_in_this_call_alone() {
        let amy = who("@amy:x", "A");
        let call = [amy.clone()];
        assert!(is_said(&from(&amy, ROOM), ROOM, &call));
        assert!(!is_said(&from(&amy, "!other:x"), ROOM, &call));
        assert!(!is_said(&from(&who("@amy:x", "B"), ROOM), ROOM, &call));
        let mut malformed = from(&amy, ROOM);
        malformed.content = serde_json::Value::Null;
        assert!(!is_said(&malformed, ROOM, &call));
    }
}
