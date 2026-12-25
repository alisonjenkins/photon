//! Who watches a screen share, in the running call over the fakes: a sharer is told in private
//! when watching starts and stops, and this device keeps who watches its own share.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, wait_for};

use std::sync::Arc;
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use photon_core::CallShared;
use photon_core::call::controls::{
    CallControlRequest, ControlsStatus, ShareChange, ShareControl, ShareState,
};
use photon_core::call::owner::CallBuilder;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::session::{CallSession, MembershipPort};
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceMessage};
use photon_platform::call_media::{CallMediaBackend, ParticipantId};
use photon_platform::devices::CameraBackend;
use photon_platform::share_audio::AudioScope;
use photon_platform::{BoxFuture, MaybeSend};
use photon_types::MediaDevice;

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

/// What the harness sent about watched shares, leaving out the call's keys.
fn words(harness: &FakeCallHarness) -> Vec<ToDeviceMessage> {
    let mut sent = harness.sent();
    sent.retain(|message| message.event_type == PeerWord::Watching.event_type());
    sent
}

fn watch(call: &Call, watched: bool) {
    call.send(CallControlRequest::WatchShare {
        user_id: PEER.to_owned(),
        watched,
    });
}

fn says(from: &ParticipantId, watching: bool) -> ReceivedToDevice {
    ReceivedToDevice {
        event_type: PeerWord::Watching.event_type(),
        user_id: from.user_id.clone(),
        device_id: from.device_id.clone(),
        content: PeerWord::Watching.content(ROOM, watching),
    }
}

#[test]
fn a_sharer_is_told_when_their_share_is_watched_and_when_it_no_longer_is() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    harness.set_sharers(vec![peer()]);
    assert!(call.run_until(|d| d.remote.is_sharing(PEER)));
    assert!(words(&harness).is_empty(), "told before anything was watched");

    watch(&call, true);
    assert!(wait_for(|| words(&harness).len() == 1), "the sharer was never told");
    watch(&call, false);
    assert!(wait_for(|| words(&harness).len() == 2), "the sharer was not told of the end");

    let words = words(&harness);
    assert!(words.iter().all(|word| word.user_id == PEER && word.device_id == "PEERDEVICE"));
    let said: Vec<_> = words
        .iter()
        .map(|word| PeerWord::Watching.holds(&word.content))
        .collect();
    assert_eq!(said, [Some(true), Some(false)]);
}

#[test]
fn a_word_that_could_not_be_sent_is_tried_again() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(wait_for(|| !harness.sent().is_empty()), "the key went out");
    harness.set_sharers(vec![peer()]);
    assert!(call.run_until(|d| d.remote.is_sharing(PEER)));

    harness.refuse_sends(1);
    watch(&call, true);
    assert!(wait_for(|| words(&harness).len() == 1), "one failed send was the last");
}

#[test]
fn a_homeserver_that_never_answers_does_not_hold_up_the_call() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(wait_for(|| !harness.sent().is_empty()), "the key went out");
    harness.set_sharers(vec![peer()]);
    assert!(call.run_until(|d| d.remote.is_sharing(PEER)));

    harness.hang_sends();
    watch(&call, true);
    assert!(call.run_until(|d| d.remote.is_watching(PEER)));
    watch(&call, false);
    let took = call
        .run_until_elapsed(|d| !d.remote.is_watching(PEER))
        .expect("the call answers");
    assert!(took < Duration::from_secs(1), "the call waited for the send: {took:?}");
}

/// A screen share that is live from its start to its stop.
#[derive(Debug, Default)]
struct LiveShare(bool);

#[derive(Debug, thiserror::Error)]
#[error("not in these tests")]
struct NotHere;

impl ShareState for LiveShare {
    type Error = NotHere;

    fn fill_status(&self, status: &mut ControlsStatus) {
        status.screen_live = self.0;
    }

    fn set_error(&mut self, _error: Option<String>) {}

    fn set_follow_active_tab(&mut self, _on: bool) {}

    async fn list_sounds(&mut self) {}

    async fn follow_audio(&mut self, _now: Duration) -> bool {
        false
    }
}

impl<M, G, S> ShareControl<M, G, S> for LiveShare
where
    M: CallMediaBackend,
    G: SfuGrantProvider + MaybeSend,
    S: MembershipPort + MaybeSend,
{
    async fn end_if_not_restored(&mut self, _session: &mut CallSession<M, G, S>) -> ShareChange {
        ShareChange::Unchanged
    }

    async fn end_if_gone(&mut self, _session: &mut CallSession<M, G, S>) -> ShareChange {
        ShareChange::Unchanged
    }

    async fn start_screen(&mut self, _session: &mut CallSession<M, G, S>) -> Result<(), NotHere> {
        self.0 = true;
        Ok(())
    }

    async fn start_camera<C: CameraBackend>(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _cameras: &C,
        _device: &MediaDevice,
    ) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn start_sound(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn start_stream(&mut self) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn start_stream_if_ready(&mut self, _session: &mut CallSession<M, G, S>) -> bool {
        false
    }

    async fn set_audio(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn stop(&mut self, _session: &mut CallSession<M, G, S>) {
        self.0 = false;
    }

    async fn leave(&mut self, _session: &mut CallSession<M, G, S>) {
        self.0 = false;
    }
}

/// The harness with a share that starts.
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

#[test]
fn who_watches_our_share_is_kept_until_they_leave_or_the_share_ends() {
    let late = ParticipantId {
        user_id: "@late:example.test".to_owned(),
        device_id: "LATEDEVICE".to_owned(),
    };
    let harness = FakeCallHarness::new(vec![peer(), late.clone()]);
    let call = Call::built_by(Arc::new(Sharing(harness.clone())));
    assert!(call.run_until(|d| d.members.others.len() == 2));

    call.send(CallControlRequest::StartScreenShare);
    assert!(call.run_until(|d| d.controls.screen_live));
    assert!(call.detail().share_watchers.is_empty());

    assert!(harness.deliver(says(&peer(), true)));
    assert!(harness.deliver(says(&late, true)));
    assert!(
        call.run_until(|d| d.share_watchers == [late.user_id.as_str(), PEER]),
        "got {:?}",
        call.detail().share_watchers
    );

    harness.set_participants(vec![peer()]);
    assert!(call.run_until(|d| d.share_watchers == [PEER]), "one who left still watches");

    call.send(CallControlRequest::StopScreenShare);
    assert!(call.run_until(|d| !d.controls.screen_live && d.share_watchers.is_empty()));

    call.send(CallControlRequest::StartScreenShare);
    assert!(call.run_until(|d| d.controls.screen_live));
    assert!(call.detail().share_watchers.is_empty(), "the last share's watcher came back");
}
