//! Being deafened is told to the others in the running call, in private, and what they say of
//! themselves is shown (spec 021 B4).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, wait_for};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_platform::call_media::ParticipantId;

fn device(user: &str, id: &str) -> ParticipantId {
    ParticipantId {
        user_id: format!("@{user}:example.test"),
        device_id: id.to_owned(),
    }
}

/// Whom the harness told, and what.
fn words(harness: &FakeCallHarness) -> Vec<(String, Option<bool>)> {
    let mut sent = harness.sent();
    sent.retain(|message| message.event_type == PeerWord::Deafened.event_type());
    sent.into_iter()
        .map(|message| {
            let holds = PeerWord::Deafened.holds(&message.content);
            (message.device_id, holds)
        })
        .collect()
}

fn says(from: &ParticipantId, deafened: bool) -> ReceivedToDevice {
    ReceivedToDevice {
        event_type: PeerWord::Deafened.event_type(),
        user_id: from.user_id.clone(),
        device_id: from.device_id.clone(),
        content: PeerWord::Deafened.content(ROOM, deafened),
    }
}

#[test]
fn everybody_in_the_call_and_whoever_joins_later_is_told() {
    let (amy, bob) = (device("amy", "AMY"), device("bob", "BOB"));
    let harness = FakeCallHarness::new(vec![amy.clone()]);
    let call = Call::connected(&harness);
    assert!(words(&harness).is_empty());

    call.send(CallControlRequest::SetDeafened(true));
    let told = |device: &str, holds| (device.to_owned(), Some(holds));
    assert!(wait_for(|| words(&harness) == [told("AMY", true)]));

    harness.set_participants(vec![amy, bob]);
    assert!(wait_for(|| words(&harness).len() == 2), "the newcomer was not told");
    assert_eq!(words(&harness)[1], told("BOB", true));

    call.send(CallControlRequest::SetDeafened(false));
    assert!(wait_for(|| words(&harness).len() == 4), "nobody was told of the end");
    let mut last = words(&harness).split_off(2);
    last.sort();
    assert_eq!(last, [told("AMY", false), told("BOB", false)]);
}

#[test]
fn a_person_is_shown_deafened_from_their_word_until_they_take_it_back() {
    let (amy, bob) = (device("amy", "AMY"), device("bob", "BOB"));
    let harness = FakeCallHarness::new(vec![amy.clone(), bob.clone()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others.len() == 2));
    assert!(harness.deliver(says(&amy, true)));
    assert!(call.run_until(|d| d.deafened == [amy.user_id.as_str()]));
    assert!(call.detail().share_watchers.is_empty(), "the words are kept apart");
    assert!(harness.deliver(says(&amy, false)));
    assert!(call.run_until(|d| d.deafened.is_empty()));

    assert!(harness.deliver(says(&bob, true)));
    assert!(call.run_until(|d| !d.deafened.is_empty()));
    harness.set_participants(vec![amy]);
    assert!(call.run_until(|d| d.deafened.is_empty()), "one who left is still shown");
}
