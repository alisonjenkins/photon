//! Asking for the keys of a large call as soon as this device is in it.
//!
//! Whoever sends hands their key to everybody who joins, once the homeserver has told them of
//! it. In a call of hundreds it has hundreds to tell, and those who send can be the last. So a
//! device that joins tells them itself, with an Olm-encrypted message, and they need not wait
//! ([`super::keys::KeyState::asked_by`]). A client that does not know the word ignores it, and
//! sends its key as it always did.

use std::sync::Arc;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;
use photon_matrixrtc::keys::Recipient;
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::ToDeviceBatch;
use photon_matrixrtc::to_device::ToDevicePort;
use photon_platform::call_media::ParticipantId;

use super::keys::HOLD_BACK_ABOVE;
use super::keys::KeyClock;
use super::keys::Timed;

/// The message that asks those of `in_call` who are among `senders` for their keys. `None` in a
/// call so small that everybody hears of a joiner at once, and when nobody sends.
pub(super) fn ask(
    room_id: &str,
    in_call: &[ParticipantId],
    senders: &[ParticipantId],
) -> Option<ToDeviceBatch> {
    if in_call.len() <= HOLD_BACK_ABOVE {
        return None;
    }
    // Only the members of the call: the media server does not decide who hears of us.
    let recipients: Vec<Recipient> = in_call
        .iter()
        .filter(|other| senders.contains(other))
        .map(|other| Recipient::new(&other.user_id, &other.device_id))
        .collect();
    (!recipients.is_empty()).then(|| ToDeviceBatch {
        event_type: PeerWord::AsksForKey.event_type(),
        recipients,
        content: PeerWord::AsksForKey.content(room_id, true),
    })
}

/// Sends each of `asks` once, until the call lets go of them. One that fails is not tried again:
/// the keys come without it, only later.
pub(super) async fn send_all<T: ToDevicePort>(
    port: Arc<T>,
    clock: Arc<dyn KeyClock>,
    mut asks: UnboundedReceiver<ToDeviceBatch>,
) {
    while let Some(ask) = asks.next().await {
        let asked = ask.recipients.len();
        match Timed::new(&*port, &*clock).send_batch(ask).await {
            Ok(missed) => tracing::info!(asked, missed = missed.len(), "asked for the call keys"),
            Err(error) => tracing::warn!(asked, %error, "asking for the call keys failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn people(count: usize) -> Vec<ParticipantId> {
        (0..count)
            .map(|n| ParticipantId {
                user_id: format!("@p{n:02}:example.org"),
                device_id: "PHONE".to_owned(),
            })
            .collect()
    }

    #[test]
    fn only_those_who_send_are_asked_and_only_members_of_the_call() {
        let all = people(24);
        let (in_call, outsider) = all.split_at(23);
        let mut senders: Vec<ParticipantId> = in_call.iter().take(2).cloned().collect();
        senders.extend_from_slice(outsider);

        let ask = ask("!call:example.org", in_call, &senders).expect("a large call");

        let asked: Vec<&str> = ask.recipients.iter().map(|to| to.user_id.as_str()).collect();
        assert_eq!(asked, ["@p00:example.org", "@p01:example.org"]);
        assert_eq!(PeerWord::of(&ask.event_type), Some(PeerWord::AsksForKey));
        assert_eq!(PeerWord::AsksForKey.holds(&ask.content), Some(true));
    }

    #[test]
    fn nobody_is_asked_in_a_small_call_or_a_silent_one() {
        let small = people(HOLD_BACK_ABOVE);
        assert_eq!(ask("!call:example.org", &small, &small), None);
        assert_eq!(ask("!call:example.org", &people(30), &[]), None);
    }
}
