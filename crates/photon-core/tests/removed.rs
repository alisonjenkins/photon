//! Being removed from a room: a notice that stays, a notification, and the room closed.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventsApi};
use photon_api::removed::RemovedApi;
use photon_api::rooms::{RoomOpenState, RoomsApi};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::timeline::{NotificationKind, TimelineApi};
use photon_client::{Removed, RoomSummary};
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";

struct World {
    core: FakeCore,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    /// In Games, with it open.
    fn new() -> Self {
        let games = RoomSummary {
            display_name: "Games".to_owned(),
            ..room_summary(GAMES)
        };
        let client = fake_client().with_room(games, Vec::new());
        let (core, session) = signed_in_core(&client);
        block_on(core.start_room_list(&session)).expect("the room list starts");
        core.poll_room_list(&session);
        block_on(core.open_room(&session, RoomId::new(GAMES))).expect("it opens");
        core.show_room(Some(GAMES));
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        Self {
            core,
            session,
            recorder,
        }
    }

    fn removed(&self, event: &str, banned: bool) {
        self.core.port().deliver_removed(Removed {
            room_id: GAMES.to_owned(),
            room_name: "Games".to_owned(),
            event_id: event.to_owned(),
            by: "Ana".to_owned(),
            banned,
            reason: Some("spam".to_owned()),
        });
        self.core.poll_room_list(&self.session);
    }

    fn lines(&self) -> Vec<String> {
        let notices = self.core.removed().snapshot();
        notices
            .iter()
            .map(|notice| notice.line.to_string())
            .collect()
    }

    fn notified(&self) -> Vec<String> {
        let events = self.recorder.events().into_iter();
        events
            .filter_map(|event| match event {
                Event::Notify(notice) if notice.kind == NotificationKind::Removed => {
                    Some(format!("{}: {}", notice.title, notice.body))
                }
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_removal_closes_the_room_and_stays_until_dismissed() {
    let world = World::new();
    world.removed("$out", false);
    assert_eq!(world.lines(), ["Ana removed you from Games"]);
    assert_eq!(world.notified(), ["Games: You were removed from this room"]);
    assert_eq!(world.core.rooms().snapshot().open, RoomOpenState::Idle);
    assert!(world.core.timeline().snapshot().room.is_none());
    assert!(world.core.room_list().snapshot().is_empty());

    // Sync can say it again.
    world.removed("$out", false);
    assert_eq!(world.notified().len(), 1);
    world.core.dismiss_removed(&RoomId::new(GAMES));
    assert!(world.lines().is_empty());
    world.removed("$out", false);
    assert!(world.lines().is_empty(), "a dismissed one came back");
}

#[test]
fn a_ban_is_named_and_a_newer_removal_takes_the_place_of_the_last() {
    let world = World::new();
    world.removed("$out", false);
    world.removed("$again", true);
    assert_eq!(world.lines(), ["Ana banned you from Games"]);
}

#[test]
fn what_people_wrote_stays_out_of_logs() {
    let world = World::new();
    world.removed("$out", false);
    let shown = format!("{:?}", world.core.removed().snapshot());
    assert!(!shown.contains("Ana") && !shown.contains("spam"), "{shown}");
}

#[test]
fn signing_out_forgets_the_notices() {
    let world = World::new();
    world.removed("$out", false);
    let World { core, session, .. } = world;
    let _signed_out = block_on(core.sign_out(session));
    assert!(core.removed().snapshot().is_empty());
}
