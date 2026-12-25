//! Controlling a shared screen in the running call over the fakes, on both sides (spec 021
//! B41).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

#[path = "support/call_harness.rs"]
mod call_harness;
#[path = "support/live_share.rs"]
mod live_share;
use call_harness::{Call, ROOM, run_for, wait_for};
use live_share::{LiveShare, desktop_did};

use std::sync::Arc;
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use photon_api::share_cut::SharePart;
use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::controls::CutShare;
use photon_core::call::owner::CallBuilder;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::screen_control::{ControlOf, ControlRequest};
use photon_matrixrtc::screen_control::{Acts, ControlWord};
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_platform::BoxFuture;
use photon_platform::call_media::ParticipantId;
use photon_types::screen_act::ScreenAct;

const PEER: &str = "@peer:example.test";
const A: ScreenAct = ScreenAct::Key {
    code: 30,
    down: true,
};
const A_UP: ScreenAct = ScreenAct::Key {
    code: 30,
    down: false,
};

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

fn says(word: &ControlWord) -> ReceivedToDevice {
    ReceivedToDevice {
        event_type: ControlWord::event_type(),
        user_id: PEER.to_owned(),
        device_id: peer().device_id,
        content: word.content(ROOM),
    }
}

fn acts(grant: u64, number: u64, acts: Vec<ScreenAct>) -> ReceivedToDevice {
    says(&ControlWord::Acts(Acts {
        grant,
        number,
        at: number.saturating_mul(100),
        acts,
    }))
}

/// The words told to the peer so far.
fn told(harness: &FakeCallHarness) -> Vec<ControlWord> {
    harness
        .sent()
        .iter()
        .filter(|message| message.event_type == ControlWord::event_type())
        .map(|message| {
            assert_eq!(message.device_id, "PEERDEVICE");
            ControlWord::read(&message.content).expect("a word that reads")
        })
        .collect()
}

fn want(call: &Call, request: ControlRequest) {
    call.send(CallControlRequest::ControlScreen(request));
}

/// The harness with a share whose monitor can be controlled.
struct Sharing(FakeCallHarness);

impl CallBuilder for Sharing {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        self.0.run_with::<LiveShare>(room_id, requests, status)
    }
}

/// Sharing a monitor in a call with the peer, who was let control it by the returned grant.
fn controlled(harness: &FakeCallHarness) -> (Call, u64) {
    let call = Call::built_by(Arc::new(Sharing(harness.clone())));
    assert!(call.run_until(|d| d.members.others == [peer()]));
    call.send(CallControlRequest::StartScreenShare);
    assert!(call.run_until(|d| d.controls.screen_live));
    assert!(harness.deliver(says(&ControlWord::Ask)));
    assert!(call.run_until(|d| d.control.asking == [PEER]));
    want(&call, ControlRequest::Allow(PEER.to_owned()));
    assert!(call.run_until(|d| d.control.controlled_by.as_deref() == Some(PEER)));
    assert!(call.detail().control.asking.is_empty());
    assert!(wait_for(|| !told(harness).is_empty()));
    let words = told(harness);
    let grant = match words[..] {
        [ControlWord::Allow(grant)] => Some(grant),
        _ => None,
    };
    assert!(grant.is_some(), "told {words:?}");
    (call, grant.unwrap_or_default())
}

#[test]
fn one_who_was_let_uses_the_shared_monitor_until_it_is_taken_back() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let (call, grant) = controlled(&harness);
    let pointer = ScreenAct::Move(5_000, 5_000);
    assert!(harness.deliver(acts(grant, 0, vec![pointer, A])));
    assert!(wait_for(|| desktop_did() == [pointer, A]));

    want(&call, ControlRequest::TakeBack);
    assert!(call.run_until(|d| d.control.controlled_by.is_none()));
    assert_eq!(desktop_did(), [pointer, A, A_UP], "the key stayed down");
    assert!(wait_for(|| told(&harness).last() == Some(&ControlWord::End)));
    assert!(harness.deliver(acts(grant, 1, vec![A])));
    run_for(Duration::from_secs(1));
    assert_eq!(desktop_did().len(), 3, "it was taken back");
}

#[test]
fn control_ends_once_not_all_of_the_monitor_is_sent() {
    for hide in [
        CallControlRequest::SetSharePaused(true),
        CallControlRequest::CutShare(CutShare::Send(Some(SharePart::LEFT_HALF))),
        CallControlRequest::StopScreenShare,
    ] {
        let harness = FakeCallHarness::new(vec![peer()]);
        let (call, grant) = controlled(&harness);
        call.send(hide.clone());
        assert!(
            call.run_until(|d| d.control.controlled_by.is_none()),
            "{hide:?}"
        );
        assert!(harness.deliver(acts(grant, 0, vec![A])));
        run_for(Duration::from_secs(1));
        assert!(desktop_did().is_empty(), "{hide:?}");
        assert!(harness.deliver(says(&ControlWord::Ask)));
        assert!(wait_for(
            || told(&harness).last() == Some(&ControlWord::Refuse)
        ));
        assert!(call.detail().control.asking.is_empty(), "{hide:?}");
    }
}

/// Watches the share the peer starts.
fn watch(harness: &FakeCallHarness, call: &Call) {
    harness.set_sharers(vec![peer()]);
    assert!(call.run_until(|d| d.remote.is_sharing(PEER)));
    call.send(CallControlRequest::WatchShare {
        user_id: PEER.to_owned(),
        watched: true,
    });
    assert!(call.run_until(|d| d.remote.is_watching(PEER)));
}

/// In a call watching the peer's share, which this device was let control by grant 7.
fn controlling(harness: &FakeCallHarness) -> Call {
    let call = Call::connected(harness);
    watch(harness, &call);
    want(&call, ControlRequest::Ask(peer()));
    assert!(call.run_until(|d| d.control.of == ControlOf::Asked(peer())));
    assert!(wait_for(|| told(harness) == [ControlWord::Ask]));
    assert!(harness.deliver(says(&ControlWord::Allow(7))));
    assert!(call.run_until(|d| d.control.of == ControlOf::Theirs(peer())));
    call
}

#[test]
fn what_is_done_reaches_the_sharer_in_order_and_few_messages() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = controlling(&harness);
    for x in 0..200 {
        want(&call, ControlRequest::Act(vec![ScreenAct::Move(x, 0)]));
    }
    want(&call, ControlRequest::Act(vec![A]));
    want(&call, ControlRequest::LetGo);
    let sent = || {
        let words = told(&harness).into_iter();
        words
            .filter_map(|word| match word {
                ControlWord::Acts(acts) => Some(acts),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(wait_for(|| sent()
        .iter()
        .any(|word| word.acts.contains(&A_UP))));
    let sent = sent();
    assert!(sent.len() < 20, "{} messages", sent.len());
    let numbers: Vec<u64> = sent.iter().map(|word| word.number).collect();
    let in_order = (0_u64..).take(numbers.len());
    assert!(numbers.iter().copied().eq(in_order), "{numbers:?}");
    let all: Vec<ScreenAct> = sent.into_iter().flat_map(|word| word.acts).collect();
    assert!(
        all.ends_with(&[ScreenAct::Move(199, 0), A, A_UP]),
        "{all:?}"
    );

    want(&call, ControlRequest::Stop);
    assert!(call.run_until(|d| d.control.of == ControlOf::Nobody));
    assert!(wait_for(|| told(&harness).last() == Some(&ControlWord::End)));
}

#[test]
fn a_no_and_the_end_of_the_share_show() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = controlling(&harness);
    harness.set_sharers(Vec::new());
    assert!(call.run_until(|d| d.control.of == ControlOf::Nobody));

    want(&call, ControlRequest::Ask(peer()));
    assert!(wait_for(
        || told(&harness).ends_with(&[ControlWord::Ask, ControlWord::End])
    ));

    watch(&harness, &call);
    want(&call, ControlRequest::Ask(peer()));
    assert!(call.run_until(|d| d.control.of == ControlOf::Asked(peer())));
    assert!(harness.deliver(says(&ControlWord::Refuse)));
    assert!(call.run_until(|d| d.control.of == ControlOf::Refused(peer())));
    assert!(
        call.run_until(|d| d.control.of == ControlOf::Nobody),
        "the no stayed"
    );
}

#[test]
fn a_yes_that_was_not_asked_for_is_given_back() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()]));
    assert!(harness.deliver(says(&ControlWord::Allow(7))));
    assert!(wait_for(|| told(&harness) == [ControlWord::End]));
    assert_eq!(call.detail().control.of, ControlOf::Nobody);
}
