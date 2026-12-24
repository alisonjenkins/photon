//! Being told when a person comes online (backlog B107), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::contract::events::Recorder;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::profiles::ProfilesApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_api::timeline::TimelineApi;
use photon_client::RoomKind;
use photon_client::RoomMember;
use photon_client::RoomSummary;
use photon_client::SeenPresence;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_core::notifications::CAME_ONLINE;
use support::{USER, block_on, fake_client, room_summary, signed_in_core};
use tokio::runtime::Builder;
use tokio::runtime::Runtime;

const BOB: &str = "@bob:example.org";
const GAMES: &str = "!games:example.org";
const CHAT: &str = "!chat:example.org";

struct World {
    client: FakeClient,
    core: FakeCore,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
    /// The waits' timers run on it.
    runtime: Runtime,
}

impl World {
    /// Signed in, sharing a room and a chat with Bob, whose card is open and says `presence`.
    fn new(presence: SeenPresence) -> Self {
        let members = || {
            [USER, BOB]
                .map(|user| RoomMember {
                    power_level: 0,
                    user_id: user.to_owned(),
                    display_name: None,
                    avatar: None,
                })
                .to_vec()
        };
        let chat = RoomSummary {
            kind: RoomKind::Direct,
            ..room_summary(CHAT)
        };
        let client = fake_client()
            .with_room(room_summary(GAMES), Vec::new())
            .with_members(GAMES, members())
            .with_room(chat, Vec::new())
            .with_members(CHAT, members());
        client.set_seen_presence(BOB, presence);
        let (core, session) = signed_in_core(&client);
        core.set_presence_refresh(Duration::from_millis(5));
        block_on(core.start_room_list(&session)).expect("the room list starts");
        core.poll_room_list(&session);
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        let world = Self {
            client,
            core,
            session,
            recorder,
            runtime: Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("a runtime"),
        };
        world.open_card();
        world
    }

    fn bob(&self) -> UserId {
        self.core.parse_user_id(BOB).expect("a user id")
    }

    fn open_card(&self) {
        let fetch = self.core.open_profile(&self.session, self.bob(), None);
        block_on(fetch.expect("the card is fetched"));
    }

    fn ask(&self, on: bool) -> Option<BoxFuture<()>> {
        self.core.tell_when_online(&self.session, self.bob(), on)
    }

    /// What Bob's card offers.
    fn offered(&self) -> Option<bool> {
        let card = self.core.profile_card().snapshot();
        card.as_ref().as_ref().expect("a card").tell_when_online
    }

    /// Run `wait` for long enough to ask several times; whether it ended.
    fn ends(&self, wait: &mut BoxFuture<()>) -> bool {
        let long = Duration::from_millis(80);
        self.runtime
            .block_on(async { tokio::time::timeout(long, wait).await.is_ok() })
    }

    fn notices(&self) -> Vec<NotificationVm> {
        let events = self.recorder.events();
        let notices = events.into_iter().filter_map(|event| match event {
            Event::Notify(notice) => Some(notice),
            _ => None,
        });
        notices.collect()
    }
}

#[test]
fn someone_waited_for_is_announced_once_when_they_come_online() {
    let world = World::new(SeenPresence::Offline);
    assert_eq!(world.offered(), Some(false));

    let mut wait = world.ask(true).expect("the wait runs");
    assert_eq!(world.offered(), Some(true));
    assert!(world.ask(true).is_none(), "a second wait runs beside it");
    world.client.set_seen_presence(BOB, SeenPresence::Unavailable);
    assert!(!world.ends(&mut wait), "away is not online");
    assert_eq!(world.notices(), []);

    world.core.close_profile();
    world.client.set_seen_presence(BOB, SeenPresence::Online);
    assert!(world.ends(&mut wait));
    assert_eq!(
        world.notices(),
        [NotificationVm {
            room: RoomId::new(CHAT),
            title: BOB.to_owned(),
            body: CAME_ONLINE.to_owned(),
            kind: NotificationKind::Online,
        }]
    );
    world.open_card();
    assert_eq!(world.offered(), None, "nothing to wait for");
}

#[test]
fn a_wait_called_off_says_nothing_and_a_new_one_replaces_it() {
    let world = World::new(SeenPresence::Offline);
    let mut first = world.ask(true).expect("the wait runs");
    assert!(world.ask(false).is_none());
    assert_eq!(world.offered(), Some(false));
    let mut second = world.ask(true).expect("the new wait runs");
    world.client.set_seen_presence(BOB, SeenPresence::Online);
    assert!(world.ends(&mut first));
    assert_eq!(world.notices(), []);
    assert!(world.ends(&mut second));
    assert_eq!(world.notices().len(), 1);
}

#[test]
fn a_wait_outlasts_a_server_that_fails_to_answer() {
    let world = World::new(SeenPresence::Offline);
    let mut wait = world.ask(true).expect("the wait runs");
    world
        .client
        .fail_next(photon_client::fake::Operation::Presence, "down");
    world.client.set_seen_presence(BOB, SeenPresence::Online);
    assert!(world.ends(&mut wait));
    assert_eq!(world.notices().len(), 1);
}

#[test]
fn someone_online_or_whose_presence_is_not_told_is_not_offered() {
    assert_eq!(World::new(SeenPresence::Online).offered(), None);

    let world = World::new(SeenPresence::Offline);
    world
        .client
        .fail_always(photon_client::fake::Operation::Presence, "refused");
    world.open_card();
    assert_eq!(world.offered(), None);
    assert!(world.ask(true).is_none());
}
