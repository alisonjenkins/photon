//! Raised hands and emoji in a call (spec 021 C5): whose show, in what order, for how long, and
//! what the user's own presses send.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::call_reactions::CALL_EMOJI;
use photon_api::call_reactions::CallReactionsApi;
use photon_api::call_reactions::CallReactionsVm;
use photon_api::call_reactions::ReactionFailure;
use photon_api::calls::Call;
use photon_api::calls::CallApi;
use photon_api::calls::Joined;
use photon_api::ringing::CallKind;
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_client::{CallReaction, RaisedHand};
use photon_core::runtime::KeyClock;
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, settle, signed_in, spawn_here};

const ROOM: &str = "!room:example.org";
const BOB: &str = "@bob:example.org";
const ANA: &str = "@ana:example.org";
const PARTY: &str = "\u{1f389}";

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

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    clock: Arc<SleepClock>,
}

impl World {
    fn new() -> Self {
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let clock = Arc::new(SleepClock::default());
        let shared: Arc<dyn KeyClock + Send + Sync> = Arc::<SleepClock>::clone(&clock);
        let core = core.with_clock(shared);
        let session = signed_in(&core, entry, USER, SECRET);
        Self {
            core,
            port,
            session,
            clock,
        }
    }

    fn join(&self) -> Call<Joined> {
        let joined = block_on(self.core.join(
            &self.session,
            self.core.idle_call(),
            RoomId::new(ROOM),
            CallKind::Video,
        ))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
        settle();
        self.wait_out();
        joined
    }

    /// Take in what waits, and run what the core waits for to its end.
    fn wait_out(&self) {
        if let Some(waiting) = self.core.poll_call_reactions(&self.session) {
            block_on(waiting);
        }
    }

    /// Take in `reaction`; the emoji it may show stays until the future that comes back ran.
    fn hear(&self, reaction: CallReaction) -> Option<BoxFuture<()>> {
        self.port.deliver_call_reaction(reaction);
        self.core.poll_call_reactions(&self.session)
    }

    fn vm(&self) -> CallReactionsVm {
        CallReactionsVm::clone(&self.core.call_reactions().snapshot())
    }

    fn hands(&self) -> Vec<String> {
        self.vm().hands.iter().map(ToString::to_string).collect()
    }

    fn emoji(&self, user: &str) -> Option<String> {
        self.vm()
            .reaction(&UserId::new(user))
            .map(ToString::to_string)
    }
}

fn raised(user: &str, raised_ms: u64) -> RaisedHand {
    RaisedHand {
        event_id: format!("$hand-{user}"),
        user_id: user.to_owned(),
        membership: format!("$member-{user}"),
        raised_ms,
    }
}

fn hand(user: &str, raised_ms: u64) -> CallReaction {
    CallReaction::Hand {
        room_id: ROOM.to_owned(),
        hand: raised(user, raised_ms),
    }
}

fn emoji(user: &str, emoji: &str) -> CallReaction {
    CallReaction::Emoji {
        room_id: ROOM.to_owned(),
        user_id: user.to_owned(),
        emoji: emoji.to_owned(),
    }
}

#[test]
fn hands_stand_in_the_order_they_went_up_whatever_order_they_came_in() {
    let world = World::new();
    let _call = world.join();
    let _ = world.hear(hand(BOB, 20));
    let _ = world.hear(hand(ANA, 10));
    let _ = world.hear(hand(BOB, 20));
    assert_eq!(world.hands(), [ANA, BOB]);
    assert_eq!(world.vm().place(&UserId::new(BOB)), Some(2));
    assert!(!world.vm().own_hand);
}

#[test]
fn a_hand_goes_down_when_it_is_taken_back_or_its_owner_leaves() {
    let world = World::new();
    let _call = world.join();
    let _ = world.hear(hand(ANA, 10));
    let _ = world.hear(hand(BOB, 20));
    let _ = world.hear(CallReaction::Redacted {
        room_id: ROOM.to_owned(),
        event_id: format!("$hand-{ANA}"),
    });
    assert_eq!(world.hands(), [BOB]);
    let _ = world.hear(CallReaction::Memberships {
        room_id: ROOM.to_owned(),
        memberships: vec![format!("$member-{ANA}")],
    });
    assert!(world.hands().is_empty());
}

#[test]
fn hands_raised_before_joining_are_found_and_those_of_other_rooms_are_not_shown() {
    let world = World::new();
    world.port.put_hand_up(ROOM, raised(BOB, 5));
    world.port.put_hand_up("!other:example.org", raised(ANA, 1));
    // Heard while in no call: nothing shows.
    assert!(world.hear(hand(ANA, 1)).is_none());
    assert!(world.hands().is_empty());

    let call = world.join();
    assert_eq!(world.hands(), [BOB]);
    let _ = world.hear(CallReaction::Hand {
        room_id: "!other:example.org".to_owned(),
        hand: raised(ANA, 1),
    });
    assert_eq!(world.hands(), [BOB]);

    let _idle = block_on(world.core.leave(call));
    settle();
    world.wait_out();
    assert_eq!(world.vm(), CallReactionsVm::default());
}

#[test]
fn a_hand_taken_back_while_the_lookup_runs_stays_down() {
    let world = World::new();
    world.port.put_hand_up(ROOM, raised(BOB, 5));
    let _call = block_on(world.core.join(
        &world.session,
        world.core.idle_call(),
        RoomId::new(ROOM),
        CallKind::Video,
    ));
    settle();
    let looking = world
        .core
        .poll_call_reactions(&world.session)
        .expect("the hands are looked up");
    let _ = world.hear(CallReaction::Redacted {
        room_id: ROOM.to_owned(),
        event_id: format!("$hand-{BOB}"),
    });
    block_on(looking);
    assert!(world.hands().is_empty());
}

#[test]
fn an_emoji_shows_for_three_seconds_and_a_second_one_waits_for_it() {
    let world = World::new();
    let _call = world.join();
    let first = world.hear(emoji(BOB, PARTY)).expect("it is taken away later");
    assert_eq!(world.emoji(BOB).as_deref(), Some(PARTY));
    // Too soon: dropped, and nothing more to wait for.
    assert!(world.hear(emoji(BOB, "\u{1f44d}")).is_none());
    assert_eq!(world.emoji(BOB).as_deref(), Some(PARTY));

    block_on(first);
    assert_eq!(world.emoji(BOB), None);
    assert_eq!(world.clock.now_ms(), 3_000);
    let _ = world.hear(emoji(BOB, "\u{1f44d}"));
    assert_eq!(world.emoji(BOB).as_deref(), Some("\u{1f44d}"));
}

#[test]
fn the_users_own_hand_goes_up_and_down_with_the_homeserver() {
    let world = World::new();
    let call = world.join();
    block_on(world.core.raise_hand(&world.session, &call, true));
    assert!(world.vm().own_hand);
    assert_eq!(world.hands(), [USER]);
    let up = world.port.hands();
    assert_eq!(up.len(), 1);

    // Already up: nothing is sent again.
    block_on(world.core.raise_hand(&world.session, &call, true));
    assert_eq!(world.port.hands(), up);

    block_on(world.core.raise_hand(&world.session, &call, false));
    assert!(!world.vm().own_hand && world.port.hands().is_empty());
}

#[test]
fn a_second_press_while_the_first_is_on_its_way_sends_nothing() {
    let world = World::new();
    let call = world.join();
    let first = world.core.raise_hand(&world.session, &call, true);
    block_on(world.core.raise_hand(&world.session, &call, true));
    assert!(!world.vm().own_hand, "the homeserver has not answered");
    block_on(first);
    assert_eq!(world.hands(), [USER]);
    assert_eq!(world.port.hands().len(), 1);
}

#[test]
fn a_refused_press_says_so_and_can_be_tried_again() {
    let world = World::new();
    let call = world.join();
    world.port.refuse_call_reactions(true);
    block_on(world.core.raise_hand(&world.session, &call, true));
    assert_eq!(world.vm().failure, Some(ReactionFailure::HandNotRaised));
    assert!(!world.vm().own_hand);

    let party = CALL_EMOJI[1];
    block_on(world.core.react_in_call(&world.session, &call, party));
    assert_eq!(world.vm().failure, Some(ReactionFailure::EmojiNotSent));
    assert_eq!(world.emoji(USER), None);

    world.port.refuse_call_reactions(false);
    block_on(world.core.raise_hand(&world.session, &call, true));
    assert_eq!(world.vm().failure, None);
    assert!(world.vm().own_hand);

    world.port.refuse_call_reactions(true);
    block_on(world.core.raise_hand(&world.session, &call, false));
    assert_eq!(world.vm().failure, Some(ReactionFailure::HandNotLowered));
    assert!(world.vm().own_hand, "it is still up for the others");
}

#[test]
fn an_own_emoji_shows_at_once_and_is_sent_once() {
    let world = World::new();
    let call = world.join();
    let party = CALL_EMOJI[1];
    let sending = world.core.react_in_call(&world.session, &call, party);
    assert_eq!(world.emoji(USER).as_deref(), Some(PARTY));
    block_on(sending);
    // Its echo from the homeserver, and an impatient second press.
    let _ = world.hear(emoji(USER, PARTY));
    block_on(world.core.react_in_call(&world.session, &call, party));
    assert_eq!(
        world.port.sent_call_reactions(),
        [(ROOM.to_owned(), PARTY.to_owned())]
    );
}

#[test]
fn the_emoji_of_someone_hidden_do_not_show_and_their_hand_does() {
    let world = World::new();
    let call = world.join();
    let _showing = world.hear(emoji(BOB, "\u{1f44f}"));
    let bob = UserId::new(BOB);
    world.core.hide_call_reactions(&bob, true);
    assert_eq!(world.emoji(BOB), None, "the one that showed stays");
    assert!(world.vm().hides(&bob));

    let _ = world.hear(emoji(BOB, "\u{1f44d}"));
    let _ = world.hear(emoji(ANA, "\u{1f44d}"));
    let _ = world.hear(hand(BOB, 5));
    assert_eq!(world.emoji(BOB), None);
    assert!(world.emoji(ANA).is_some());
    assert_eq!(world.hands(), [BOB]);

    // It holds in the next call.
    let _idle = block_on(world.core.leave(call));
    settle();
    world.wait_out();
    let _call = world.join();
    let _ = world.hear(emoji(BOB, "\u{1f44d}"));
    assert_eq!(world.emoji(BOB), None);
    world.core.hide_call_reactions(&bob, false);
    let _ = world.hear(emoji(BOB, "\u{1f44d}"));
    assert!(world.emoji(BOB).is_some());
}
