//! Being called (spec 021 T010): what rings, for how long, what stops it, and what the user is
//! told, over a port that delivers the alerts sync would.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::Poll;
use std::time::Duration;

use photon_api::RoomId;
use photon_api::calls::{Call, CallApi, Joined};
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::ringing::{CallKind, OutgoingState, RingingApi};
use photon_api::rooms::RoomsApi;
use photon_api::session::{BoxFuture, Session, SessionApi, SignedIn};
use photon_api::sounds::SoundId;
use photon_api::timeline::{NotificationKind, TimelineApi};
use photon_client::{CallAlert, CallIntent, CallMember, CallNotification, RoomKind, RoomSummary};
use photon_core::runtime::KeyClock;
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, room_summary, settle, signed_in, spawn_here};

const DM: &str = "!dm:example.org";
const OTHER: &str = "!other:example.org";
const BOB: &str = "@bob:example.org";

/// Time passes only while something sleeps.
#[derive(Debug, Default)]
struct SleepClock(AtomicU64);

impl KeyClock for SleepClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sleep(&self, ms: u64) -> BoxFuture<()> {
        self.0.fetch_add(ms, Ordering::Relaxed);
        Box::pin(async {})
    }
}

/// Time passes only when the test says so.
#[derive(Debug, Clone, Default)]
struct StoodClock(Arc<AtomicU64>);

impl StoodClock {
    fn pass(&self, seconds: u64) {
        self.0.fetch_add(seconds.saturating_mul(1_000), Ordering::Relaxed);
        settle();
    }
}

impl KeyClock for StoodClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sleep(&self, ms: u64) -> BoxFuture<()> {
        let (now, until) = (Arc::clone(&self.0), self.now_ms().saturating_add(ms));
        Box::pin(std::future::poll_fn(move |_| {
            if now.load(Ordering::Relaxed) >= until {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }))
    }
}

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    fn new() -> Self {
        Self::timed_by(Arc::new(SleepClock::default()))
    }

    fn timed_by(clock: Arc<dyn KeyClock + Send + Sync>) -> Self {
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let core = core.with_clock(clock);
        let session = signed_in(&core, entry, USER, SECRET);
        let recorder = Arc::new(Recorder::default());
        let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
        core.attach_events(sink);
        block_on(core.start_room_list(&session)).expect("the room list opens");
        Self {
            core,
            port,
            session,
            recorder,
        }
    }

    /// Deliver `alert` and take it in, as the app does when it wakes.
    fn hear(&self, alert: CallAlert) -> Option<BoxFuture<()>> {
        self.port.deliver_call_alert(alert);
        self.core.poll_ringing(&self.session)
    }

    /// These people are in the call of [`DM`] now.
    fn in_call(&self, users: &[&str]) -> Option<BoxFuture<()>> {
        self.port.report_rooms(vec![RoomSummary {
            call: users.iter().map(|user| member(user)).collect(),
            kind: RoomKind::Direct,
            ..room_summary(DM)
        }]);
        self.core.poll_room_list(&self.session);
        self.core.poll_ringing(&self.session)
    }

    /// The rooms that ring, in order.
    fn ringing(&self) -> Vec<String> {
        let shown = self.core.ringing().snapshot();
        shown
            .calls
            .iter()
            .map(|call| call.room.to_string())
            .collect()
    }

    fn rings_heard(&self) -> usize {
        self.recorder
            .events()
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::PlaySound {
                        sound: SoundId::Ring,
                        ..
                    }
                )
            })
            .count()
    }

    fn told(&self) -> Vec<String> {
        self.recorder
            .events()
            .into_iter()
            .filter_map(|event| match event {
                Event::Notify(notice) if notice.kind == NotificationKind::Call => {
                    Some(format!("{}: {}", notice.title, notice.body))
                }
                _ => None,
            })
            .collect()
    }
}

fn member(user: &str) -> CallMember {
    CallMember {
        user_id: user.to_owned(),
        display_name: None,
        avatar: None,
    }
}

/// Bob calls in [`DM`], for ten seconds.
fn from_bob() -> CallNotification {
    CallNotification {
        room_id: DM.to_owned(),
        room_name: "Bob".to_owned(),
        notification_id: "$ring".to_owned(),
        caller: member(BOB),
        ring: true,
        direct: true,
        by_name: false,
        intent: CallIntent::Audio,
        rings_for: Duration::from_secs(10),
    }
}

fn declined_by(user: &str) -> CallAlert {
    CallAlert::Declined {
        room_id: DM.to_owned(),
        notification_id: "$ring".to_owned(),
        user_id: user.to_owned(),
    }
}

#[test]
fn a_call_in_a_direct_chat_rings_with_who_calls_and_for_what() {
    let world = World::new();
    let ringing = world.hear(CallAlert::Started(from_bob()));
    assert!(ringing.is_some(), "nothing keeps the call ringing");

    let shown = world.core.ringing().snapshot();
    let [call] = &*shown.calls else {
        panic!("one call should ring: {shown:?}");
    };
    assert_eq!(call.room, RoomId::new(DM));
    assert_eq!(call.caller.as_str(), BOB);
    assert_eq!(&*call.caller_name, "bob");
    assert_eq!(call.kind, CallKind::Voice);
}

#[test]
fn the_ringtone_repeats_until_the_time_runs_out() {
    let world = World::new();
    let ringing = world
        .hear(CallAlert::Started(from_bob()))
        .expect("it rings");
    block_on(ringing);
    assert_eq!(world.rings_heard(), 4, "at 0, 3, 6 and 9 seconds");
    assert!(world.ringing().is_empty(), "it rings on past its lifetime");
    assert!(
        world.hear(CallAlert::Started(from_bob())).is_some(),
        "a later call does not ring"
    );
}

#[test]
fn a_second_call_joins_the_ringing_that_runs_already() {
    let world = World::new();
    let ringing = world.hear(CallAlert::Started(from_bob()));
    let second = world.hear(CallAlert::Started(CallNotification {
        room_id: OTHER.to_owned(),
        ..from_bob()
    }));
    assert!(ringing.is_some() && second.is_none());
    assert_eq!(world.ringing(), [OTHER, DM], "the newest is first");
}

#[test]
fn a_new_call_in_a_ringing_room_replaces_the_old_one() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let _ = world.hear(CallAlert::Started(CallNotification {
        notification_id: "$again".to_owned(),
        ..from_bob()
    }));
    assert_eq!(world.ringing(), [DM]);
    block_on(world.core.decline_call(&world.session, &RoomId::new(DM)));
    assert_eq!(
        world.port.declined_calls(),
        [(DM.to_owned(), "$again".to_owned())]
    );
}

#[test]
fn a_group_call_rings_whoever_is_asked_for_by_name() {
    let world = World::new();
    let ringing = world.hear(CallAlert::Started(CallNotification {
        direct: false,
        by_name: true,
        ..from_bob()
    }));
    assert!(ringing.is_some());
    assert_eq!(world.ringing(), [DM]);
}

#[test]
fn a_group_call_and_a_quiet_one_notify_without_ringing() {
    for quiet in [
        CallNotification {
            direct: false,
            ..from_bob()
        },
        CallNotification {
            ring: false,
            ..from_bob()
        },
    ] {
        let world = World::new();
        assert!(world.hear(CallAlert::Started(quiet)).is_none());
        assert!(world.ringing().is_empty());
        assert_eq!(world.told(), ["Bob: bob started a call"]);
    }
}

#[test]
fn a_ringing_call_is_a_desktop_notice_only_while_the_window_has_no_focus() {
    let world = World::new();
    world.core.focus_changed(true);
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    assert!(world.told().is_empty(), "{:?}", world.told());

    let world = World::new();
    world.core.focus_changed(false);
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    assert_eq!(world.told(), ["Bob: Incoming voice call"]);
}

#[test]
fn declining_stops_it_and_tells_the_caller() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let told = world.core.decline_call(&world.session, &RoomId::new(DM));
    assert!(
        world.ringing().is_empty(),
        "it stops before the answer is sent"
    );
    block_on(told);
    assert_eq!(
        world.port.declined_calls(),
        [(DM.to_owned(), "$ring".to_owned())]
    );
    block_on(world.core.decline_call(&world.session, &RoomId::new(DM)));
    assert_eq!(world.port.declined_calls().len(), 1, "nothing rings now");
}

#[test]
fn a_decline_on_another_device_stops_it_and_the_callers_own_does_not() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let _ = world.hear(declined_by(BOB));
    assert_eq!(world.ringing(), [DM]);
    let _ = world.hear(declined_by(USER));
    assert!(world.ringing().is_empty());
}

#[test]
fn joining_here_stops_it() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let joined = world
        .core
        .join(&world.session, world.core.idle_call(), RoomId::new(DM), CallKind::Video);
    assert!(world.ringing().is_empty());
    assert!(block_on(joined).is_ok());
    settle();
    assert_eq!(world.port.take_requests().last(), Some(&"join_call"));
}

#[test]
fn joining_on_another_device_stops_it() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let _ = world.in_call(&[BOB]);
    assert_eq!(world.ringing(), [DM]);
    let _ = world.in_call(&[BOB, USER]);
    assert!(world.ringing().is_empty());
}

#[test]
fn the_caller_giving_up_stops_it_once_they_were_seen_in_the_call() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let _ = world.in_call(&[]);
    assert_eq!(
        world.ringing(),
        [DM],
        "the caller's membership is still on its way"
    );
    let _ = world.in_call(&[BOB]);
    let _ = world.in_call(&[]);
    assert!(world.ringing().is_empty());
}

#[test]
fn a_call_this_account_is_in_already_does_not_ring() {
    let world = World::new();
    let _ = world.in_call(&[USER]);
    assert!(world.hear(CallAlert::Started(from_bob())).is_none());
    assert!(world.ringing().is_empty() && world.told().is_empty());
}

#[test]
fn during_another_call_the_ringtone_plays_once() {
    let world = World::new();
    let joined = block_on(world.core.join(
        &world.session,
        world.core.idle_call(),
        RoomId::new(OTHER), CallKind::Video
    ));
    assert!(joined.is_ok());
    settle();
    let ringing = world
        .hear(CallAlert::Started(from_bob()))
        .expect("it rings");
    block_on(ringing);
    assert_eq!(world.rings_heard(), 1);
}

#[test]
fn signing_out_stops_it() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let ringing = world.core.ringing();
    let _signing_out = world.core.sign_out(world.session);
    assert!(ringing.snapshot().calls.is_empty());
}

/// The rooms the list marks with a missed call.
fn missed(world: &World) -> Vec<String> {
    let rooms = world.core.room_list().snapshot();
    rooms
        .iter()
        .filter(|row| row.missed_call)
        .map(|row| row.id.to_string())
        .collect()
}

#[test]
fn a_call_that_rings_out_is_missed_until_the_room_is_opened() {
    let world = World::new();
    let _ = world.in_call(&[BOB]);
    let ringing = world.hear(CallAlert::Started(from_bob()));
    assert!(missed(&world).is_empty(), "it still rings");
    block_on(ringing.expect("it rings"));
    assert_eq!(missed(&world), [DM]);

    drop(world.core.open_room(&world.session, RoomId::new(DM)));
    assert!(missed(&world).is_empty());
}

#[test]
fn a_caller_who_gives_up_was_missed_and_a_call_taken_or_declined_was_not() {
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let _ = world.in_call(&[BOB]);
    let _ = world.in_call(&[]);
    assert_eq!(missed(&world), [DM]);

    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    let _ = world.in_call(&[BOB, USER]);
    let _ = world.in_call(&[]);
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    drop(world.core.decline_call(&world.session, &RoomId::new(DM)));
    assert!(missed(&world).is_empty());
}

fn join_dm(world: &World) {
    let joined = world
        .core
        .join(&world.session, world.core.idle_call(), RoomId::new(DM), CallKind::Video);
    assert!(block_on(joined).is_ok());
    settle();
}

#[test]
fn starting_a_call_rings_the_others() {
    let world = World::new();
    let _ = world.in_call(&[]);
    join_dm(&world);
    assert_eq!(
        world.port.announced_calls(),
        [(DM.to_owned(), CallIntent::Video)]
    );
}

#[test]
fn joining_or_answering_someone_elses_call_rings_nobody() {
    let world = World::new();
    let _ = world.in_call(&[BOB]);
    join_dm(&world);
    assert!(world.port.announced_calls().is_empty());

    // The room list has not caught up with the caller's membership.
    let world = World::new();
    let _ringing = world.hear(CallAlert::Started(from_bob()));
    join_dm(&world);
    assert!(world.port.announced_calls().is_empty());
}

/// What the user is told of the call they started, and how often they heard it ring.
fn outgoing(world: &World) -> (Option<OutgoingState>, usize) {
    let call = world.core.outgoing_call().snapshot();
    let heard = world.recorder.events().into_iter().filter(|event| {
        matches!(
            event,
            Event::PlaySound {
                sound: SoundId::Ringback,
                ..
            }
        )
    });
    (call.as_ref().as_ref().map(|call| call.state), heard.count())
}

/// The user calls Bob, who is not there; the call, and the clock it is timed by.
fn calling_bob() -> (World, StoodClock, Call<Joined>) {
    let clock = StoodClock::default();
    let world = World::timed_by(Arc::new(clock.clone()));
    let _ = world.in_call(&[]);
    let joined = world.core.join(
        &world.session,
        world.core.idle_call(),
        RoomId::new(DM),
        CallKind::Video,
    );
    let Ok(call) = block_on(joined) else {
        panic!("the call should connect");
    };
    settle();
    (world, clock, call)
}

#[test]
fn a_call_rings_for_the_caller_until_it_is_answered() {
    let (world, clock, _call) = calling_bob();
    let _ = world.in_call(&[USER]);
    assert_eq!(outgoing(&world), (Some(OutgoingState::Ringing), 1));
    clock.pass(4);
    assert_eq!(outgoing(&world), (Some(OutgoingState::Ringing), 2));
    let _ = world.in_call(&[USER, BOB]);
    clock.pass(4);
    assert_eq!(outgoing(&world), (None, 2));
}

#[test]
fn a_call_nobody_answers_says_so_until_someone_comes_late() {
    let (world, clock, _call) = calling_bob();
    for _ in 0..10 {
        clock.pass(4);
    }
    assert_eq!(outgoing(&world), (Some(OutgoingState::NoAnswer), 8));
    let _ = world.in_call(&[USER, BOB]);
    assert_eq!(outgoing(&world).0, None);
}

#[test]
fn a_declined_call_says_so_and_rings_no_more() {
    let (world, clock, _call) = calling_bob();
    // The user's own other device declines nothing here.
    let _ = world.hear(declined_by(USER));
    assert_eq!(outgoing(&world).0, Some(OutgoingState::Ringing));
    let _ = world.hear(declined_by(BOB));
    for _ in 0..10 {
        clock.pass(4);
    }
    assert_eq!(outgoing(&world), (Some(OutgoingState::Declined), 1));
}

#[test]
fn hanging_up_stops_the_ringing() {
    let (world, clock, call) = calling_bob();
    let _ = block_on(world.core.leave(call));
    clock.pass(4);
    assert_eq!(outgoing(&world), (None, 1));
}

#[test]
fn a_call_in_a_group_or_with_someone_in_it_does_not_ring_for_the_caller() {
    let world = World::new();
    world.port.report_rooms(vec![room_summary(DM)]);
    world.core.poll_room_list(&world.session);
    join_dm(&world);
    assert_eq!(outgoing(&world), (None, 0));

    let world = World::new();
    let _ = world.in_call(&[BOB]);
    join_dm(&world);
    assert_eq!(outgoing(&world), (None, 0));
}
