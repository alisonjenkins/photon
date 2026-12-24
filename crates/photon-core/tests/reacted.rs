//! Notifications about reactions to the user's messages (spec 021, R7), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::contract::events::Recorder;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::jump::JumpApi;
use photon_api::room_notify::RoomAlerts;
use photon_api::room_notify::RoomNotifyApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_api::timeline::TimelineApi;
use photon_client::Reacted;
use photon_client::RoomSummary;
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";

fn want(core: &FakeCore) {
    core.edit_setting("notifications", "reactions", Edit::Toggle(true))
        .expect("the row takes the edit");
}

struct World {
    core: FakeCore,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    fn new(wanted: bool) -> Self {
        let games = RoomSummary {
            display_name: "Games".to_owned(),
            ..room_summary(GAMES)
        };
        let client = fake_client().with_room(games, Vec::new());
        let (core, session) = signed_in_core(&client);
        block_on(core.start_room_list(&session)).expect("the room list starts");
        core.poll_room_list(&session);
        if wanted {
            want(&core);
        }
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        Self {
            core,
            session,
            recorder,
        }
    }

    /// Have `by` react with `emoji` to the message `$mine` of the room `room`.
    fn react(&self, room: &str, by: &str, emoji: Option<&str>) {
        self.core.port().deliver_reacted(Reacted {
            room_id: room.to_owned(),
            event_id: "$mine".to_owned(),
            by: by.to_owned(),
            emoji: emoji.map(ToOwned::to_owned),
        });
        self.core.poll_room_list(&self.session);
    }

    fn notices(&self) -> Vec<NotificationVm> {
        let events = self.recorder.events().into_iter();
        events
            .filter_map(|event| match event {
                Event::Notify(notice) => Some(notice),
                _ => None,
            })
            .collect()
    }

    fn message(&self) -> Option<String> {
        let room = RoomId::new(GAMES);
        self.core
            .notified_message(&room, NotificationKind::Reaction)
            .map(|event| event.to_string())
    }
}

#[test]
fn a_reaction_notifies_only_someone_who_asked_for_it() {
    let world = World::new(false);
    world.react(GAMES, "Ana", Some("👍"));
    assert_eq!(world.notices(), []);

    want(&world.core);
    world.core.poll_room_list(&world.session);
    assert_eq!(world.notices(), [], "an earlier one is not told later");
}

#[test]
fn a_reaction_says_who_and_where_and_leads_to_the_message() {
    let world = World::new(true);
    assert_eq!(world.message(), None);

    world.react(GAMES, "Ana", Some("👍"));
    world.react(GAMES, "Games", None);
    world.react("!elsewhere:example.org", "Ana", Some("👍"));

    let said: Vec<_> = world
        .notices()
        .into_iter()
        .map(|notice| (notice.room, notice.title, notice.body, notice.kind))
        .collect();
    let notice = |title: &str, body: &str| {
        let (title, body) = (title.to_owned(), body.to_owned());
        (RoomId::new(GAMES), title, body, NotificationKind::Reaction)
    };
    assert_eq!(
        said,
        [
            notice("Ana in Games", "Reacted 👍 to your message"),
            notice("Games", "Reacted to your message"),
        ]
    );
    assert_eq!(world.message().as_deref(), Some("$mine"));
}

#[test]
fn a_reaction_in_the_room_being_read_is_not_told() {
    let world = World::new(true);
    world.core.focus_changed(true);
    world.core.show_room(Some(GAMES));
    world.react(GAMES, "Ana", Some("👍"));
    assert_eq!(world.notices(), []);
}

#[test]
fn a_reaction_in_a_room_that_does_not_pop_up_is_not_told() {
    let world = World::new(true);
    let quiet = RoomAlerts {
        pop_ups: false,
        ..RoomAlerts::default()
    };
    world.core.set_room_alerts(&RoomId::new(GAMES), quiet);
    world.react(GAMES, "Ana", Some("👍"));
    assert_eq!(world.notices(), []);
}
