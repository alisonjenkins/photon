//! Notifications say who wrote a message and what, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::contract::events::Recorder;
use photon_api::events::Event;
use photon_api::events::EventsApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_client::ItemContent;
use photon_client::NoticeSaid;
use photon_client::NoticeWords;
use photon_client::RoomSummary;
use photon_client::UnreadCounts;
use photon_core::FakeCore;
use photon_core::FakePort;
use support::{block_on, fake_client, lock_photon, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";

fn said(by: &str, body: &str, html: Option<&str>) -> NoticeWords {
    NoticeWords::Said(Box::new(NoticeSaid {
        by: by.to_owned(),
        content: ItemContent::Text {
            body: body.to_owned(),
        },
        formatted: html.map(ToOwned::to_owned),
    }))
}

struct World {
    core: FakeCore,
    session: Session<SignedIn>,
    recorder: Arc<Recorder>,
}

impl World {
    fn new() -> Self {
        let (core, session) = signed_in_core(&fake_client());
        block_on(core.start_room_list(&session)).expect("the room list starts");
        let recorder = Arc::new(Recorder::default());
        core.attach_events(recorder.clone());
        let world = Self {
            core,
            session,
            recorder,
        };
        world.unread(0, 0);
        world
    }

    const fn port(&self) -> &FakePort {
        self.core.port()
    }

    /// Sync reports so many unread messages and mentions in the room.
    fn unread(&self, notifications: u64, highlights: u64) {
        self.port().report_rooms(vec![RoomSummary {
            display_name: "Games".to_owned(),
            unread: UnreadCounts {
                messages: notifications,
                notifications,
                highlights,
            },
            ..room_summary(GAMES)
        }]);
        self.core.poll_room_list(&self.session);
    }

    /// The title and body of each notification.
    fn told(&self) -> Vec<(String, String)> {
        let events = self.recorder.events().into_iter();
        events
            .filter_map(|event| match event {
                Event::Notify(notice) => Some((notice.title, notice.body)),
                _ => None,
            })
            .collect()
    }

    /// What is told of one new message that says `words`.
    fn told_of(&self, words: NoticeWords) -> (String, String) {
        self.port().set_notified_words(GAMES, false, words);
        self.unread(1, 0);
        self.told().pop().expect("a notification")
    }
}

fn pair(title: &str, body: &str) -> (String, String) {
    (title.to_owned(), body.to_owned())
}

#[test]
fn a_message_says_who_wrote_it_and_what() {
    let told = World::new().told_of(said("Ana", "Chess at <eight>?", None));
    assert_eq!(told, pair("Ana in Games", "Chess at <eight>?"));

    let told = World::new().told_of(said("Games", "Hello", None));
    assert_eq!(told, pair("Games", "Hello"), "a chat has the person's name");
}

#[test]
fn a_mention_says_that_it_is_one() {
    let world = World::new();
    world
        .port()
        .set_notified_words(GAMES, true, said("Ana", "Your move", None));
    world.unread(1, 1);
    assert_eq!(world.told(), [pair("Ana mentioned you in Games", "Your move")]);
}

#[test]
fn a_message_heard_after_the_count_rose_is_told_once_it_is() {
    let world = World::new();
    world
        .port()
        .set_notified_words(GAMES, false, NoticeWords::NotYet);
    world.unread(1, 0);
    assert_eq!(world.told(), [], "it waits for the words");

    world
        .port()
        .set_notified_words(GAMES, false, said("Ana", "Your move", None));
    world.core.poll_room_list(&world.session);
    world.core.poll_room_list(&world.session);
    assert_eq!(world.told(), [pair("Ana in Games", "Your move")]);
}

#[test]
fn closed_spoilers_and_hidden_words_do_not_show() {
    let html = "So <span data-mx-spoiler>he dies</span>, https://a.example/x";
    let told = World::new().told_of(said("Ana", "So he dies, https://a.example/x", Some(html)));
    assert_eq!(told.1, "So Spoiler, https://a.example/x");

    let world = World::new();
    world
        .core
        .edit_setting("privacy", "hidden-words", Edit::Text("finale".to_owned()))
        .expect("the row takes the edit");
    let told = world.told_of(said("Ana", "What a finale", None));
    assert_eq!(told, pair("Games", "New message"));
}

#[test]
fn a_long_message_is_cut() {
    let (_, body) = World::new().told_of(said("Ana", &"é".repeat(1_000), None));
    assert_eq!(body, format!("{}…", "é".repeat(300)));
}

#[test]
fn nothing_of_a_message_shows_when_switched_off_or_locked() {
    let world = World::new();
    world
        .core
        .edit_setting("notifications", "message-text", Edit::Toggle(false))
        .expect("the row takes the edit");
    let told = world.told_of(said("Ana", "Your move", None));
    assert_eq!(told, pair("Games", "New message"));

    let world = World::new();
    lock_photon(&world.core);
    let told = world.told_of(said("Ana", "Your move", None));
    assert_eq!(told, pair("Photon is locked", "You have new messages"));
}
