//! The call key exchange in the running call, over the fakes: our key is set on join and sent to
//! the people in the call, a joiner gets it, a leaver triggers a rotation, and a key a peer sends
//! reaches the media session.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, wait_for};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use photon_matrixrtc::call_lock::CallLock;
use photon_matrixrtc::keys::{
    CallKey, CallKeyRing, EVENT_TYPE, KeySend, KeySource, OsKeySource, Recipient, key_content,
};
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::quick_keys;
use photon_matrixrtc::quick_keys::QuickKeys;
use photon_matrixrtc::to_device::{
    ReceivedToDevice, ToDeviceError, ToDeviceMessage, ToDevicePort,
};
use photon_platform::BoxFuture;
use photon_platform::call_media::ParticipantId;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::key_delivery::deliver;
use photon_core::call::keys::{KeyClock, KeyExchange, KeyState};
use photon_core::call::owner::fake::FakeCallHarness;

fn peer(user: &str, device: &str) -> ParticipantId {
    ParticipantId {
        user_id: format!("@{user}:example.test"),
        device_id: device.to_owned(),
    }
}

/// The key bytes a to-device message carries, from its wire content.
fn key_in(content: &serde_json::Value) -> Vec<u8> {
    let text = content["media_key"]["key"].as_str().expect("a key");
    CallKey::from_base64(text)
        .expect("valid key")
        .expose_bytes()
        .to_vec()
}

fn index_in(content: &serde_json::Value) -> u64 {
    content["media_key"]["index"].as_u64().expect("an index")
}

#[test]
fn our_key_is_set_on_the_media_session_when_the_call_connects() {
    let harness = FakeCallHarness::new(vec![]);
    let _call = Call::connected(&harness);

    assert!(wait_for(|| !harness.frame_keys().is_empty()));

    let keys = harness.frame_keys();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].participant, harness.own());
    assert_eq!(keys[0].index, 0);
    assert_eq!(keys[0].bytes.len(), 16);
}

#[test]
fn our_key_is_sent_to_a_participant_already_in_the_call() {
    let existing = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![existing.clone()]);
    let _call = Call::connected(&harness);

    assert!(wait_for(|| !harness.sent().is_empty()));

    let sent = harness.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].event_type, EVENT_TYPE);
    assert_eq!(sent[0].user_id, existing.user_id);
    assert_eq!(sent[0].device_id, existing.device_id);
    let own_key = &harness.frame_keys()[0];
    assert_eq!(key_in(&sent[0].content), own_key.bytes);
    assert_eq!(index_in(&sent[0].content), 0);
}

#[test]
fn a_joiner_gets_the_current_key_and_nobody_else_gets_it_again() {
    let first = peer("peer", "PEERDEVICE");
    let second = peer("late", "LATEDEVICE");
    let harness = FakeCallHarness::new(vec![first.clone()]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| harness.sent().len() == 1));

    harness.set_participants(vec![first.clone(), second.clone()]);
    assert!(wait_for(|| harness.sent().len() == 2));

    let sent = harness.sent();
    assert_eq!(sent[1].user_id, second.user_id);
    assert_eq!(sent[1].device_id, second.device_id);
    assert_eq!(key_in(&sent[1].content), harness.frame_keys()[0].bytes);
    assert_eq!(
        sent.iter().filter(|m| m.user_id == first.user_id).count(),
        1,
        "the first participant already had the key"
    );
}

/// A peer who reloads comes back with an empty key ring. Their leave and join can land in one
/// sync, so they never show as gone; they must still get our key again and be subscribed to
/// again, or they cannot hear us and their tiles never return.
#[test]
fn a_device_that_joins_anew_gets_the_current_key_again_and_is_subscribed_to_again() {
    let reloads = peer("peer", "PEERDEVICE");
    let stays = peer("stays", "STAYSDEVICE");
    let harness = FakeCallHarness::new(vec![reloads.clone(), stays.clone()]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| harness.sent().len() == 2));
    let subscribes = |who: &ParticipantId| {
        harness
            .subscribed()
            .iter()
            .filter(|(participant, _)| participant == who)
            .count()
    };
    assert!(wait_for(|| subscribes(&reloads) == 2));

    harness.rejoin(&reloads);
    assert!(
        wait_for(|| harness.sent().len() == 3),
        "no second key message to the device that joined anew; sent: {}",
        harness.sent().len()
    );

    let sent = harness.sent();
    assert_eq!(sent[2].user_id, reloads.user_id);
    assert_eq!(sent[2].device_id, reloads.device_id);
    assert_eq!(key_in(&sent[2].content), harness.frame_keys()[0].bytes);
    assert_eq!(
        index_in(&sent[2].content),
        0,
        "a rejoin is not a leave: no rotation"
    );
    assert!(
        wait_for(|| subscribes(&reloads) == 4),
        "their tracks were not subscribed to again"
    );
    assert_eq!(
        sent.iter().filter(|m| m.user_id == stays.user_id).count(),
        1,
        "the peer who stayed already had the key"
    );
    assert_eq!(
        subscribes(&stays),
        2,
        "the peer who stayed keeps their tracks"
    );
}

#[test]
fn a_leave_rotates_the_key_to_those_who_remain_and_switches_after_the_delay() {
    let stays = peer("peer", "PEERDEVICE");
    let leaves = peer("gone", "GONEDEVICE");
    let harness = FakeCallHarness::new(vec![stays.clone(), leaves]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| harness.sent().len() == 2));
    let first_key = harness.frame_keys()[0].bytes.clone();

    harness.set_participants(vec![stays.clone()]);
    assert!(wait_for(|| harness.sent().len() == 3));

    let sent = harness.sent();
    assert_eq!(sent[2].user_id, stays.user_id);
    assert_eq!(index_in(&sent[2].content), 1);
    assert_ne!(key_in(&sent[2].content), first_key);
    assert!(
        harness.frame_keys().iter().all(|k| k.index == 0),
        "the new key is not used before its delay"
    );

    assert!(wait_for(|| harness.frame_keys().len() == 2));
    let switched = &harness.frame_keys()[1];
    assert_eq!(switched.participant, harness.own());
    assert_eq!(switched.index, 1);
    assert_eq!(switched.bytes, key_in(&sent[2].content));
}

#[test]
fn a_key_a_peer_sends_reaches_the_media_session() {
    let sender = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![sender.clone()]);
    let _call = Call::connected(&harness);
    // The first key is ours; wait for it before injecting.
    assert!(wait_for(|| !harness.frame_keys().is_empty()));

    let theirs = CallKey::from_bytes(vec![0x42; 16]);
    let content = key_content(
        ROOM,
        &Recipient::new(&sender.user_id, &sender.device_id),
        3,
        &theirs,
    );
    assert!(harness.deliver(ReceivedToDevice {
        event_type: EVENT_TYPE.to_owned(),
        user_id: sender.user_id.clone(),
        device_id: sender.device_id.clone(),
        content,
    }));

    assert!(wait_for(|| harness.frame_keys().len() == 2));
    let got = &harness.frame_keys()[1];
    assert_eq!(got.participant, sender);
    assert_eq!(got.index, 3);
    assert_eq!(got.bytes, vec![0x42; 16]);
}

/// `sender` sends its key `bytes` at `index`.
fn send_key(harness: &FakeCallHarness, sender: &ParticipantId, index: u8, bytes: u8) {
    let content = key_content(
        ROOM,
        &Recipient::new(&sender.user_id, &sender.device_id),
        index,
        &CallKey::from_bytes(vec![bytes; 16]),
    );
    assert!(harness.deliver(ReceivedToDevice {
        event_type: EVENT_TYPE.to_owned(),
        user_id: sender.user_id.clone(),
        device_id: sender.device_id.clone(),
        content,
    }));
}

/// The keys of `who` the media session has now, as index and first byte.
fn keys_of(harness: &FakeCallHarness, who: &ParticipantId) -> Vec<(u8, u8)> {
    harness
        .frame_keys()
        .iter()
        .filter(|key| key.participant == *who)
        .map(|key| (key.index, key.bytes[0]))
        .collect()
}

#[test]
fn a_key_waits_until_its_sender_is_in_the_call() {
    let here = peer("peer", "PEERDEVICE");
    let late = peer("late", "LATEDEVICE");
    let harness = FakeCallHarness::new(vec![here.clone()]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| !harness.sent().is_empty()));

    send_key(&harness, &late, 0, 0x11);
    send_key(&harness, &late, 1, 0x22);
    // Later in the same feed, so once it is in, the two before it were dealt with.
    send_key(&harness, &here, 0, 0x33);
    assert!(wait_for(|| keys_of(&harness, &here) == [(0, 0x33)]));
    assert!(keys_of(&harness, &late).is_empty());

    harness.set_participants(vec![here, late.clone()]);
    assert!(wait_for(
        || keys_of(&harness, &late) == [(0, 0x11), (1, 0x22)]
    ));
}

/// Their membership can lapse and come back without them noticing, and then they do not send
/// their key again.
#[test]
fn the_keys_of_someone_who_left_stop_working_until_they_are_back() {
    let stays = peer("peer", "PEERDEVICE");
    let leaves = peer("gone", "GONEDEVICE");
    let harness = FakeCallHarness::new(vec![stays.clone(), leaves.clone()]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| harness.sent().len() == 2));
    send_key(&harness, &stays, 0, 0x33);
    send_key(&harness, &leaves, 0, 0x11);
    assert!(wait_for(|| keys_of(&harness, &leaves) == [(0, 0x11)]));

    harness.set_participants(vec![stays.clone()]);
    assert!(wait_for(|| keys_of(&harness, &leaves).is_empty()));
    assert_eq!(keys_of(&harness, &stays), [(0, 0x33)]);

    harness.set_participants(vec![stays, leaves.clone()]);
    assert!(wait_for(|| keys_of(&harness, &leaves) == [(0, 0x11)]));
}

#[test]
fn only_so_many_keys_from_outside_the_call_are_kept() {
    let here = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![here.clone()]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| !harness.sent().is_empty()));

    let outside: Vec<ParticipantId> = (0..257)
        .map(|n| peer("outside", &format!("DEVICE{n}")))
        .collect();
    for sender in &outside {
        send_key(&harness, sender, 0, 0x11);
    }
    send_key(&harness, &here, 0, 0x33);
    assert!(wait_for(|| keys_of(&harness, &here) == [(0, 0x33)]));

    let mut everyone = outside.clone();
    everyone.push(here);
    harness.set_participants(everyone);
    assert!(wait_for(|| !keys_of(&harness, &outside[256]).is_empty()));
    assert!(!keys_of(&harness, &outside[1]).is_empty());
    assert!(
        keys_of(&harness, &outside[0]).is_empty(),
        "the oldest key was kept past the limit"
    );
}

#[test]
fn a_key_claimed_for_another_device_is_refused() {
    let sender = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![sender.clone()]);
    let _call = Call::connected(&harness);
    assert!(wait_for(|| !harness.frame_keys().is_empty()));

    let content = key_content(
        ROOM,
        &Recipient::new("@other:example.test", "OTHERDEVICE"),
        3,
        &CallKey::from_bytes(vec![0x42; 16]),
    );
    assert!(harness.deliver(ReceivedToDevice {
        event_type: EVENT_TYPE.to_owned(),
        user_id: sender.user_id,
        device_id: sender.device_id,
        content,
    }));

    // Let the owner see it; a refused key never reaches the session.
    let _ = wait_for(|| harness.frame_keys().len() > 1);
    assert_eq!(harness.frame_keys().len(), 1);
}

/// A clock a test moves by hand; its sleeps return at once.
#[derive(Default)]
struct ManualClock(AtomicU64);

impl KeyClock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    fn sleep(&self, _ms: u64) -> BoxFuture<'static, ()> {
        Box::pin(std::future::ready(()))
    }
}

/// Records what the exchange sends.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<ToDeviceMessage>>>);

impl Recorder {
    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    /// The key indices sent to `device`, in order.
    fn indices_to(&self, device: &str) -> Vec<u64> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|message| message.device_id == device)
            .map(|message| index_in(&message.content))
            .collect()
    }
}

impl ToDevicePort for Recorder {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        self.0.lock().unwrap().push(message);
        Ok(())
    }
}

const SWITCH_DELAY_MS: u64 = 5_000;

/// The key exchange alone, on a clock the test moves, with what it wants sent.
struct Exchange<T> {
    keys: KeyState,
    port: T,
    clock: Arc<ManualClock>,
    queued: UnboundedReceiver<KeySend>,
}

impl<T: ToDevicePort> Exchange<T> {
    async fn participants_changed(&mut self, known: &[ParticipantId], now: &[ParticipantId]) {
        self.keys.participants_changed(known, now);
        self.deliver().await;
    }

    async fn switch_at(&mut self, now_ms: u64) -> Option<u8> {
        self.clock.0.store(now_ms, Ordering::SeqCst);
        let switched = self.keys.switch();
        self.deliver().await;
        switched
    }

    async fn retry_unsent(&mut self) {
        self.keys.retry_unsent();
        self.deliver().await;
    }

    async fn deliver(&mut self) {
        while let Ok(send) = self.queued.try_recv() {
            let sent = deliver(&self.port, &*self.clock, send).await;
            self.keys.sent(&sent);
        }
    }

    fn timer_wait(&self) -> Option<Duration> {
        self.keys.timer_wait()
    }
}

fn exchange<T: ToDevicePort>(port: T, clock: &Arc<ManualClock>) -> Exchange<T> {
    let own = peer("me", "OWNDEVICE");
    let source: Box<dyn KeySource> = Box::new(OsKeySource);
    let ring = CallKeyRing::new(ROOM, &own.user_id, &own.device_id, source, SWITCH_DELAY_MS);
    let (_feed, incoming) = futures_channel::mpsc::unbounded();
    let (queue, queued) = futures_channel::mpsc::unbounded();
    let (_, keys) = KeyExchange {
        port: Arc::new(()),
        incoming,
        ring,
        own,
        clock: clock.clone(),
        hold: None,
    }
    .split(queue);
    Exchange {
        keys,
        port,
        clock: Arc::clone(clock),
        queued,
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime")
        .block_on(future)
}

#[test]
fn a_joiner_before_the_switch_gets_the_rotated_key_as_well_as_the_current_one() {
    let stays = peer("peer", "PEERDEVICE");
    let leaves = peer("gone", "GONEDEVICE");
    let rejoins = peer("gone", "BACKDEVICE");
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let everyone = [stays.clone(), leaves];
    let rest = [stays.clone()];

    block_on(async {
        keys.participants_changed(&[], &everyone).await;
        // The leave rotates to key 1, used from `SWITCH_DELAY_MS` on.
        keys.participants_changed(&everyone, &rest).await;
        clock.0.store(1_000, Ordering::SeqCst);
        keys.participants_changed(&rest, &[stays.clone(), rejoins.clone()])
            .await;
    });

    assert_eq!(
        port.indices_to(&rejoins.device_id),
        [0, 1],
        "the joiner needs the key in use and the one the call switches to"
    );
    assert_eq!(
        port.indices_to(&stays.device_id),
        [0, 1],
        "nobody else is sent a key again"
    );
}

#[test]
fn a_leave_and_a_join_seen_together_send_the_joiner_each_key_once() {
    let stays = peer("peer", "PEERDEVICE");
    let leaves = peer("gone", "GONEDEVICE");
    let joins = peer("late", "LATEDEVICE");
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let before = [stays.clone(), leaves];

    block_on(async {
        keys.participants_changed(&[], &before).await;
        keys.participants_changed(&before, &[stays, joins.clone()])
            .await;
    });

    let mut to_joiner = port.indices_to(&joins.device_id);
    to_joiner.sort_unstable();
    assert_eq!(to_joiner, [0, 1]);
}

/// Refuses every send to one device and records the rest.
#[derive(Clone)]
struct Unreachable {
    device: String,
    delivered: Recorder,
}

impl ToDevicePort for Unreachable {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        if message.device_id == self.device {
            return Err(ToDeviceError {
                reason: "device unknown".to_owned(),
            });
        }
        self.delivered.send(message).await
    }
}

#[test]
fn a_key_send_that_fails_is_sent_again_on_a_later_tick() {
    let existing = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![existing.clone()]);
    harness.refuse_sends(1);
    let _call = Call::connected(&harness);

    // The first send fails. Nothing but the owner's own tick can send it again.
    assert!(
        wait_for(|| !harness.sent().is_empty()),
        "the key never reached the peer after its first send failed"
    );

    let sent = harness.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].user_id, existing.user_id);
    assert_eq!(sent[0].device_id, existing.device_id);
    assert_eq!(index_in(&sent[0].content), 0);
    assert_eq!(key_in(&sent[0].content), harness.frame_keys()[0].bytes);
}

#[test]
fn a_failed_key_send_sets_the_retry_timer_and_a_leave_clears_it() {
    let unreachable = peer("fresh", "FRESHDEVICE");
    let clock = Arc::new(ManualClock::default());
    let port = Unreachable {
        device: unreachable.device_id.clone(),
        delivered: Recorder::default(),
    };
    let mut keys = exchange(port.clone(), &clock);
    assert_eq!(keys.timer_wait(), None, "an idle call sets no key timer");

    block_on(keys.participants_changed(&[], std::slice::from_ref(&unreachable)));

    assert_eq!(
        keys.timer_wait(),
        Some(Duration::from_secs(1)),
        "the failed send is due again after its back-off"
    );

    // They leave with nobody else in the call. The rotation that follows has no one to go to,
    // so only its switch is left on the timer: the retry went with the leaver.
    block_on(keys.participants_changed(std::slice::from_ref(&unreachable), &[]));
    clock.0.store(2_000, Ordering::SeqCst);
    block_on(keys.retry_unsent());

    assert_eq!(
        keys.timer_wait(),
        Some(Duration::from_millis(SWITCH_DELAY_MS - 2_000))
    );
    assert!(port.delivered.0.lock().unwrap().is_empty());
}

/// A homeserver that takes the request and never answers.
struct Hung;

impl ToDevicePort for Hung {
    async fn send(&self, _message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        std::future::pending().await
    }
}

#[test]
fn a_key_send_that_never_returns_does_not_hold_up_the_subscribe() {
    let existing = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![existing.clone()]);
    harness.hang_sends();
    let _call = Call::connected(&harness);

    assert!(
        wait_for(|| !harness.subscribed().is_empty()),
        "the peer's tracks were never subscribed while the key send hung"
    );

    assert!(
        harness
            .subscribed()
            .iter()
            .all(|(participant, _)| *participant == existing)
    );
    assert!(harness.sent().is_empty(), "the send is still out");
}

#[test]
fn a_key_send_that_never_returns_is_given_up_and_kept_for_a_retry() {
    let joiner = peer("peer", "PEERDEVICE");
    // This clock's sleeps return at once, so the send's time limit has always just passed.
    let clock = Arc::new(ManualClock::default());
    let mut keys = exchange(Hung, &clock);

    let finished = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime")
        .block_on(async {
            tokio::time::timeout(
                Duration::from_secs(2),
                keys.participants_changed(&[], std::slice::from_ref(&joiner)),
            )
            .await
            .is_ok()
        });

    assert!(finished, "a hung send stalled the key exchange");
    assert_eq!(
        keys.timer_wait(),
        Some(Duration::from_secs(1)),
        "the send that was given up is retried like a failed one"
    );
}

#[test]
fn a_mute_is_heard_while_a_key_send_hangs() {
    let harness = FakeCallHarness::new(vec![peer("peer", "PEERDEVICE")]);
    harness.hang_sends();
    let call = Call::connected(&harness);
    assert!(wait_for(|| !harness.subscribed().is_empty()));

    assert!(call.detail().controls.microphone_live);
    call.send(CallControlRequest::SetMuted(true));

    assert!(
        call.run_until(|detail| !detail.controls.microphone_live),
        "the mute waited for the homeserver"
    );
}

#[test]
fn a_joiner_gets_the_key_while_the_send_to_somebody_else_hangs() {
    let hangs = peer("peer", "PEERDEVICE");
    let harness = FakeCallHarness::new(vec![hangs.clone()]);
    harness.hang_sends();
    let _call = Call::connected(&harness);
    assert!(wait_for(|| !harness.subscribed().is_empty()));
    harness.answer_sends();

    let joiner = peer("late", "LATEDEVICE");
    harness.set_participants(vec![hangs, joiner.clone()]);

    assert!(wait_for(|| {
        harness
            .sent()
            .iter()
            .any(|message| message.device_id == joiner.device_id)
    }));
}

#[test]
fn leaves_close_together_share_one_key_and_do_not_put_the_switch_off() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people: Vec<ParticipantId> = (0..6)
        .map(|n| peer(&format!("p{n}"), &format!("DEVICE{n}")))
        .collect();
    let stays = &people[0].device_id;

    block_on(async {
        keys.participants_changed(&[], &people).await;
        for gone in 1..=4_u32 {
            clock.0.store(u64::from(gone) * 1_000, Ordering::SeqCst);
            let left = people.len() - usize::try_from(gone).unwrap();
            keys.participants_changed(&people[..=left], &people[..left])
                .await;
        }
        assert_eq!(port.indices_to(stays), [0, 1], "one key for the first leave");

        // The first leave was at 1 s.
        let switch = 1_000 + SWITCH_DELAY_MS;
        assert_eq!(keys.switch_at(switch - 1).await, None);
        assert_eq!(keys.switch_at(switch).await, Some(1), "the later leaves did not delay it");
        assert_eq!(port.indices_to(stays), [0, 1, 2], "one key for the other three");
        assert_eq!(keys.switch_at(switch + SWITCH_DELAY_MS).await, Some(2));
        assert_eq!(keys.switch_at(switch + 3 * SWITCH_DELAY_MS).await, None);
    });

    assert_eq!(port.indices_to(stays), [0, 1, 2]);
    // The first to go has no key made after they went, nor has the last of them the third.
    assert_eq!(port.indices_to("DEVICE5"), [0]);
    assert_eq!(port.indices_to("DEVICE2"), [0, 1]);
}

#[test]
fn somebody_who_joins_before_the_second_key_is_sent_that_one_too() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let [stays, first, second, joins] =
        ["stays", "first", "second", "joins"].map(|name| peer(name, name));

    block_on(async {
        let all = [stays.clone(), first, second.clone()];
        keys.participants_changed(&[], &all).await;
        let rest = [stays.clone(), second];
        keys.participants_changed(&all, &rest).await;
        keys.participants_changed(&rest, &[stays, joins]).await;
        assert_eq!(port.indices_to("joins"), [0, 1]);
        assert_eq!(keys.switch_at(SWITCH_DELAY_MS).await, Some(1));
    });

    assert_eq!(port.indices_to("joins"), [0, 1, 2]);
}

/// The media server may have handed them media under the key in use while they waited.
#[test]
fn somebody_let_in_during_a_switch_gets_the_next_key_and_never_the_one_in_use() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let [stays, leaves, waits, later] =
        ["stays", "leaves", "waits", "later"].map(|name| peer(name, name));

    block_on(async {
        let all = [stays.clone(), leaves];
        keys.participants_changed(&[], &all).await;
        keys.participants_changed(&all, std::slice::from_ref(&stays))
            .await;
        let with_first = [stays.clone(), waits.clone()];
        keys.keys
            .participants_let_in(std::slice::from_ref(&stays), &with_first, &[waits]);
        keys.deliver().await;
        assert_eq!(port.indices_to("waits"), [1]);

        assert_eq!(keys.switch_at(SWITCH_DELAY_MS).await, Some(1));
        let with_both = [with_first.as_slice(), std::slice::from_ref(&later)].concat();
        keys.keys
            .participants_let_in(&with_first, &with_both, &[later]);
        keys.deliver().await;
    });

    assert_eq!(port.indices_to("later"), [2], "nor when no switch waits");
    assert_eq!(port.indices_to("waits"), [1, 2]);
}

/// More than a device that sends nothing hands its key to.
fn crowd(size: usize) -> Vec<ParticipantId> {
    (0..size)
        .map(|n| peer(&format!("p{n}"), &format!("DEVICE{n}")))
        .collect()
}

/// A device that is muted keeps its key until it speaks. A joiner and a leaver cost it nothing.
#[test]
fn who_sends_nothing_in_a_large_call_hands_out_a_key_only_once_they_do() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(22);

    block_on(async {
        assert!(!keys.keys.sending(false));
        keys.participants_changed(&[], &people[..21]).await;
        keys.participants_changed(&people[..21], &people).await;
        keys.participants_changed(&people, &people[1..]).await;
        assert_eq!(port.count(), 0);
        assert_eq!(keys.timer_wait(), None);

        assert!(keys.keys.sending(true));
        keys.deliver().await;
        assert_eq!(port.count(), 21, "everybody there, in one go");
        assert!(port.indices_to("DEVICE0").is_empty());
        assert_eq!(port.indices_to("DEVICE1"), [0], "nobody had the first key");
        assert!(!keys.keys.sending(true), "once");
    });
}

#[test]
fn whoever_left_with_the_key_cannot_open_what_is_sent_after_a_silence() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(30);

    block_on(async {
        keys.participants_changed(&[], &people).await;
        assert_eq!(port.count(), 30);
        keys.keys.sending(true);
        keys.keys.sending(false);

        // Shortly after, a leave is dealt with as if something was sent still.
        clock.0.store(119_999, Ordering::SeqCst);
        keys.participants_changed(&people, &people[1..]).await;
        assert_eq!(port.indices_to("DEVICE1"), [0, 1]);
        assert_eq!(keys.switch_at(119_999 + SWITCH_DELAY_MS).await, Some(1));

        keys.participants_changed(&people[1..], &people[2..]).await;
        assert_eq!(port.indices_to("DEVICE2"), [0, 1], "nothing is sent, nor any key");
        assert_eq!(keys.switch_at(500_000).await, None);

        keys.keys.sending(true);
        assert_eq!(keys.switch_at(500_000).await, Some(2), "the new key is used at once");
    });
    assert_eq!(port.indices_to("DEVICE2"), [0, 1, 2]);
    assert_eq!(port.indices_to("DEVICE1"), [0, 1]);
}

/// Two leaves, and silence before the switch to the key made for the first.
#[test]
fn a_second_key_that_is_due_is_held_back_too() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(30);

    block_on(async {
        keys.participants_changed(&[], &people).await;
        keys.participants_changed(&people, &people[1..]).await;
        keys.participants_changed(&people[1..], &people[2..]).await;
        keys.keys.sending(false);
        assert_eq!(keys.switch_at(SWITCH_DELAY_MS).await, Some(1));
        assert_eq!(port.indices_to("DEVICE2"), [0, 1]);
        keys.keys.sending(true);
        assert_eq!(keys.switch_at(SWITCH_DELAY_MS).await, Some(2));
    });
    assert_eq!(port.indices_to("DEVICE2"), [0, 1, 2]);
    assert_eq!(port.indices_to("DEVICE1"), [0, 1]);
}

#[test]
fn a_call_that_becomes_small_is_sent_the_key_at_once() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(21);

    block_on(async {
        keys.keys.sending(false);
        keys.participants_changed(&[], &people).await;
        assert_eq!(port.count(), 0);
        keys.participants_changed(&people, &people[..20]).await;
    });
    assert_eq!(port.count(), 20);
    assert_eq!(port.indices_to("DEVICE0"), [0]);
}

#[test]
fn a_device_that_joined_anew_or_was_let_in_meanwhile_gets_a_key_it_can_use() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(25);

    block_on(async {
        keys.participants_changed(&[], &people).await;
        keys.keys.sending(false);
        // The first came back, so what it was sent is gone.
        keys.participants_changed(&people[1..], &people).await;
        keys.keys.sending(true);
        keys.deliver().await;
        assert_eq!(port.indices_to("DEVICE0"), [0, 0]);
        assert_eq!(port.indices_to("DEVICE1"), [0]);

        keys.keys.sending(false);
        clock.0.store(200_000, Ordering::SeqCst);
        let more = crowd(26);
        keys.keys.participants_let_in(&people, &more, &more[25..]);
        keys.keys.sending(true);
        keys.deliver().await;
    });
    assert_eq!(port.indices_to("DEVICE25"), [1], "never the key from before");
}

#[test]
fn a_joiner_who_asks_gets_the_keys_at_once_and_only_once() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(30);
    let asker = &people[29];

    block_on(async {
        keys.participants_changed(&[], &people[..29]).await;
        keys.participants_changed(&people[..29], &people[1..29]).await;
        assert!(keys.keys.asked_by(asker));
        assert!(!keys.keys.asked_by(asker), "it was answered");
        keys.deliver().await;
        assert_eq!(port.indices_to("DEVICE29"), [0, 1], "the key in use and the next");

        keys.participants_changed(&people[1..29], &people[1..]).await;
        assert_eq!(port.indices_to("DEVICE29"), [0, 1], "it has them");
        clock.0.store(60_000, Ordering::SeqCst);
        keys.keys.look_for_askers();
        keys.deliver().await;
        assert_eq!(port.indices_to("DEVICE1"), [0, 1], "it came, so nothing changes");

        // It comes back without what it was sent, before anybody asks.
        keys.participants_changed(&people[1..29], &people[1..]).await;
    });
    assert_eq!(port.indices_to("DEVICE29"), [0, 1, 0, 1]);
}

#[test]
fn a_key_made_since_the_ask_is_sent_once_the_joiner_is_seen() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(30);

    block_on(async {
        keys.participants_changed(&[], &people[..29]).await;
        assert!(keys.keys.asked_by(&people[29]));
        keys.participants_changed(&people[..29], &people[1..29]).await;
        keys.participants_changed(&people[1..29], &people[1..]).await;
    });
    assert_eq!(port.indices_to("DEVICE29"), [0, 1]);
}

#[test]
fn whoever_asks_and_never_comes_loses_the_key_and_is_not_answered_again() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port.clone(), &clock);
    let people = crowd(30);

    block_on(async {
        keys.participants_changed(&[], &people[..29]).await;
        assert!(keys.keys.asked_by(&people[29]));
        clock.0.store(29_999, Ordering::SeqCst);
        keys.keys.look_for_askers();
        assert_eq!(keys.timer_wait(), None, "it may still come");

        clock.0.store(30_000, Ordering::SeqCst);
        keys.keys.look_for_askers();
        keys.deliver().await;
        assert_eq!(port.indices_to("DEVICE1"), [0, 1]);
        assert_eq!(port.indices_to("DEVICE29"), [0]);
        let elsewhere = ParticipantId {
            device_id: "ANOTHER".to_owned(),
            ..people[29].clone()
        };
        assert!(!keys.keys.asked_by(&elsewhere), "nor any other device of theirs");

        // Seen in the call, they are treated as everybody.
        keys.participants_changed(&people[..29], &people).await;
    });
    assert_eq!(port.indices_to("DEVICE29"), [0, 0, 1]);
}

#[test]
fn a_device_that_sends_nothing_or_is_in_a_small_call_answers_nobody() {
    let clock = Arc::new(ManualClock::default());
    let port = Recorder::default();
    let mut keys = exchange(port, &clock);
    let people = crowd(30);

    block_on(async {
        keys.participants_changed(&[], &people[..20]).await;
        assert!(!keys.keys.asked_by(&people[29]), "a small call");
        keys.participants_changed(&people[..20], &people[..29]).await;
        keys.keys.sending(false);
        clock.0.store(200_000, Ordering::SeqCst);
        assert!(!keys.keys.asked_by(&people[29]), "it is silent");
    });
}

/// Asks for the key as a device of `sender` does.
fn ask_for_key(harness: &FakeCallHarness, sender: &ParticipantId) {
    assert!(harness.deliver(ReceivedToDevice {
        event_type: PeerWord::AsksForKey.event_type(),
        user_id: sender.user_id.clone(),
        device_id: sender.device_id.clone(),
        content: PeerWord::AsksForKey.content(ROOM, true),
    }));
}

/// The whole call: those who send are asked, and this device answers somebody of the room who
/// is not seen in the call yet, but nobody else.
#[test]
fn a_large_call_asks_for_keys_and_answers_who_may_have_them() {
    let people = crowd(25);
    let outsider = peer("outsider", "OUTSIDE");
    let early = peer("early", "EARLY");
    let harness = FakeCallHarness::new(people.clone());
    harness.set_off_room(vec![outsider.user_id.clone()]);
    let _call = Call::connected(&harness);
    let keys_sent = |who: &ParticipantId| {
        let sent = harness.sent();
        sent.iter()
            .filter(|message| message.event_type == EVENT_TYPE && message.device_id == who.device_id)
            .count()
    };
    assert!(wait_for(|| keys_sent(&people[24]) == 1));
    let asked = harness.sent();
    assert!(asked.iter().any(|message| {
        message.event_type == PeerWord::AsksForKey.event_type()
            && message.device_id == people[0].device_id
    }));

    ask_for_key(&harness, &outsider);
    ask_for_key(&harness, &early);
    assert!(wait_for(|| keys_sent(&early) == 1));
    assert_eq!(keys_sent(&outsider), 0);
}

/// What `who` sent through the homeserver, for the exchange.
fn from(who: &ParticipantId, event_type: String, content: serde_json::Value) -> ReceivedToDevice {
    ReceivedToDevice {
        event_type,
        user_id: who.user_id.clone(),
        device_id: who.device_id.clone(),
        content,
    }
}

fn recipient(who: &ParticipantId) -> Recipient {
    Recipient::new(&who.user_id, &who.device_id)
}

/// Somebody leaves a large call: the new key goes to the rest at once over the media server,
/// where only they can open it.
#[test]
fn a_new_key_goes_over_the_media_server_to_those_who_stay() {
    let clock = Arc::new(ManualClock::default());
    let mut keys = exchange(Recorder::default(), &clock);
    let people = crowd(30);
    let own = Recipient::new("@me:example.test", "OWNDEVICE");
    let mut quick: Vec<QuickKeys> = people[..2]
        .iter()
        .map(|who| QuickKeys::new(ROOM, recipient(who)))
        .collect();

    block_on(async {
        keys.participants_changed(&[], &people).await;
        assert!(keys.keys.take_words().is_empty(), "nobody's public key is known yet");
        let sent = keys.port.0.lock().unwrap().clone();
        for (who, theirs) in people.iter().zip(&mut quick) {
            let first = sent.iter().find(|sent| sent.device_id == who.device_id).unwrap();
            assert!(theirs.learn(&own, &first.content), "ours goes with every key");
            let word = from(who, quick_keys::event_type(), theirs.content());
            keys.keys.learn_public_key(&word);
        }

        keys.keys.participants_changed(&people, &people[1..]);
        let words = keys.keys.take_words();
        assert_eq!(words.len(), 1, "before the homeserver was asked anything");
        let (sender, index, key) = quick[1].open(&words[0]).unwrap();
        assert_eq!((sender, index), (own, 1));
        assert!(quick[0].open(&words[0]).is_none());

        keys.deliver().await;
        let sent = keys.port.0.lock().unwrap().clone();
        let last = sent.iter().rfind(|sent| sent.device_id == "DEVICE1").unwrap();
        assert_eq!(key_in(&last.content), key.expose_bytes(), "the same goes the usual way");
    });
}

#[test]
fn nothing_goes_over_the_media_server_in_a_small_call() {
    let clock = Arc::new(ManualClock::default());
    let mut keys = exchange(Recorder::default(), &clock);
    let people = crowd(20);
    let theirs = QuickKeys::new(ROOM, recipient(&people[1]));

    block_on(async {
        keys.participants_changed(&[], &people).await;
        let word = from(&people[1], quick_keys::event_type(), theirs.content());
        keys.keys.learn_public_key(&word);
        keys.participants_changed(&people, &people[1..]).await;
    });
    assert!(keys.keys.take_words().is_empty());
}

/// The whole call: whoever sends a key is told our public key, and from then on theirs reach
/// the media over the media server, and ours reach them.
#[test]
fn keys_travel_over_the_media_server_both_ways() {
    let people = crowd(25);
    let harness = FakeCallHarness::new(people.clone());
    let _call = Call::connected(&harness);
    let sent_to = |who: &ParticipantId, event_type: &str| -> Vec<serde_json::Value> {
        let sent = harness.sent().into_iter();
        sent.filter(|message| {
            message.event_type == event_type && message.device_id == who.device_id
        })
        .map(|message| message.content)
        .collect()
    };
    let other = &people[3];
    let own = harness.own();
    let own = Recipient::new(&own.user_id, &own.device_id);
    let mut quick = QuickKeys::new(ROOM, recipient(other));
    let with_key = |index: u8, quick: &QuickKeys| {
        let key = CallKey::from_bytes(vec![index; 16]);
        let mut content = key_content(ROOM, &recipient(other), index, &key);
        content[quick_keys::field()] = quick.public();
        from(other, EVENT_TYPE.to_owned(), content)
    };

    // Whoever sends learns it with the word that asks for keys, and is not told again for a while.
    let ask = PeerWord::AsksForKey.event_type();
    assert!(wait_for(|| !sent_to(other, &ask).is_empty()));
    assert!(quick.learn(&own, &sent_to(other, &ask)[0]));
    harness.advance_clock(Duration::from_secs(31));

    assert!(harness.deliver(with_key(4, &quick)));
    assert!(wait_for(|| keys_of(&harness, other).contains(&(4, 4))));
    harness.advance_clock(Duration::from_secs(4));
    assert!(harness.deliver(with_key(5, &quick)));
    assert!(wait_for(|| !sent_to(other, &quick_keys::event_type()).is_empty()));
    let told = sent_to(other, &quick_keys::event_type());
    assert_eq!(told.len(), 1);
    assert!(quick.learn(&own, &told[0]));

    let key = CallKey::from_bytes(vec![7; 16]);
    harness.say_words(&quick.seal(6, &key, std::slice::from_ref(&own)).remove(0));
    assert!(wait_for(|| keys_of(&harness, other).contains(&(6, 7))));

    harness.set_participants(people[1..].to_vec());
    assert!(wait_for(|| !harness.words().is_empty()));
    let (sender, index, _) = quick.open(&harness.words()[0]).unwrap();
    assert_eq!((sender, index), (own, 1));
}

#[test]
fn nobody_is_answered_while_the_call_is_locked() {
    let people = crowd(25);
    let harness = FakeCallHarness::new(people.clone());
    let mut users: Vec<_> = people.iter().map(|who| who.user_id.clone()).collect();
    users.push(harness.own().user_id);
    harness.set_call_lock(CallLock::of(&serde_json::json!({
        "admitted": users,
        "joins": [0],
    })));
    let _call = Call::connected(&harness);
    assert!(wait_for(|| !harness.sent().is_empty()));
    let early = peer("early", "EARLY");

    ask_for_key(&harness, &early);
    // Deliveries are taken in order, so the ask was heard once this key is there.
    send_key(&harness, &people[0], 3, 9);
    assert!(wait_for(|| keys_of(&harness, &people[0]).contains(&(3, 9))));
    assert!(harness.sent().iter().all(|message| message.device_id != early.device_id));
}

/// The whole call: muted with the camera off, then unmuted.
#[test]
fn unmuting_in_a_large_call_sends_the_key_to_everybody() {
    let harness = FakeCallHarness::new(vec![]);
    let call = Call::connected(&harness);
    call.send(CallControlRequest::SetMuted(true));
    call.send(CallControlRequest::SetCameraOn(false));
    assert!(call.run_until(|detail| {
        !detail.controls.microphone_live && !detail.controls.camera_live
    }));
    harness.advance_clock(Duration::from_secs(121));

    let keys_sent = || {
        let sent = harness.sent();
        sent.iter().filter(|message| message.event_type == EVENT_TYPE).count()
    };
    let people = crowd(25);
    harness.set_participants(people.clone());
    assert!(wait_for(|| harness.subscribed().len() >= 50));
    harness.set_participants(people[1..].to_vec());
    call_harness::run_for(Duration::from_secs(2));
    assert_eq!(keys_sent(), 0);

    call.send(CallControlRequest::SetMuted(false));
    assert!(wait_for(|| keys_sent() == 24));
}
