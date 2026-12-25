//! A room used as a forum, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::forum::ForumApi;
use photon_api::forum::ForumPost;
use photon_api::forum::ForumVm;
use photon_api::pins::PinsApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::RoomPowers;
use photon_client::RoomSummary;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";
const CHAT: &str = "!chat:example.org";

/// `body` said at `at`, in the thread of `root` if any.
fn said(id: &str, body: &str, at: u64, root: Option<&str>) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.thread_root = root.map(ToOwned::to_owned);
        event.timestamp_ms = at;
    }
    item
}

/// Three posts with answers, the first answered last, and two without.
fn client() -> FakeClient {
    let mut joined = said("j", "", 9, None);
    if let ItemBody::Event(event) = &mut joined.body {
        event.content = ItemContent::Unsupported {
            event_type: "m.room.power_levels".to_owned(),
        };
    }
    let items = vec![
        said("raid", "Raid on Friday\nWho comes?", 1, None),
        said("maps", "Maps", 2, None),
        said("mods", "Mods", 3, None),
        said("quiet", "Nobody answers this", 4, None),
        said("d1", "sure", 5, Some("$mods")),
        said("p1", "which?", 6, Some("$maps")),
        said("r1", "me", 7, Some("$raid")),
        said("newest", "Newest", 8, None),
        joined,
    ];
    let games = RoomSummary {
        powers: RoomPowers {
            edit_room: true,
            ..RoomPowers::default()
        },
        ..room_summary(GAMES)
    };
    fake_client()
        .with_room(games, items)
        .with_room(room_summary(CHAT), vec![said("hi", "hi", 1, None)])
}

fn open(core: &FakeCore, session: &Session<SignedIn>, room: &str) {
    core.show_room(Some(room));
    block_on(core.open_room(session, RoomId::new(room))).expect("opens");
    let follow = core.follow_forum(session, &RoomId::new(room));
    assert!(block_on(follow.expect("another room")), "it was not read");
    core.pump();
}

fn in_a_forum() -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(&client().with_forum(GAMES));
    open(&core, &session, GAMES);
    (core, session)
}

fn forum(core: &FakeCore) -> ForumVm {
    let vm = core.forum().snapshot();
    vm.as_ref().clone().unwrap_or_else(|| panic!("no room"))
}

fn titles(core: &FakeCore) -> Vec<String> {
    let posts = forum(core).posts;
    posts.iter().map(|post| post.title.to_string()).collect()
}

fn first(core: &FakeCore, title: &str) -> ForumPost {
    let posts = forum(core).posts;
    let found = posts.iter().find(|post| &*post.title == title);
    found.cloned().unwrap_or_else(|| panic!("no {title}"))
}

#[test]
fn a_chat_has_no_posts() {
    let (core, session) = signed_in_core(&client());
    open(&core, &session, GAMES);
    assert!(!forum(&core).on);
    assert_eq!(titles(&core), Vec::<String>::new());
}

#[test]
fn posts_with_and_without_answers_are_listed_by_what_was_said_last() {
    let (core, _session) = in_a_forum();
    // "Mods" is on the next page of threads, so for now it is one of the messages.
    assert_eq!(
        titles(&core),
        [
            "Newest",
            "Raid on Friday",
            "Maps",
            "Nobody answers this",
            "Mods"
        ]
    );

    let raid = first(&core, "Raid on Friday");
    assert_eq!(raid.root, Some(EventId::new("$raid")));
    assert_eq!(raid.text.as_deref(), Some("Who comes?"));
    assert_eq!(&*raid.replies, "1 reply");
    assert!(raid.latest.is_some_and(|latest| latest.ends_with(": me")));
}

#[test]
fn older_posts_come_page_by_page_and_once() {
    let (core, _session) = in_a_forum();
    assert!(forum(&core).more);
    block_on(core.more_posts().expect("there are more"));

    assert!(!forum(&core).more);
    assert!(core.more_posts().is_none());
    assert_eq!(
        titles(&core),
        [
            "Newest",
            "Raid on Friday",
            "Maps",
            "Mods",
            "Nobody answers this"
        ]
    );
    assert!(first(&core, "Mods").latest.is_some());
}

#[test]
fn older_posts_that_fail_can_be_asked_for_again() {
    let client = client().with_forum(GAMES);
    let (core, session) = signed_in_core(&client);
    open(&core, &session, GAMES);
    client.fail_next(Operation::Threads, "no");
    block_on(core.more_posts().expect("there are more"));
    assert!(forum(&core).failed);
    block_on(core.more_posts().expect("it can be tried again"));
    assert!(!forum(&core).failed);
}

#[test]
fn a_room_becomes_a_forum_and_a_chat_again() {
    let (core, session) = signed_in_core(&client());
    open(&core, &session, GAMES);

    let change = core.set_forum(&session, true).expect("it may be changed");
    assert!(forum(&core).changing);
    assert!(core.set_forum(&session, true).is_none(), "asked twice");
    block_on(change);
    assert!(!forum(&core).changing);
    let room = RoomId::new(GAMES);
    block_on(core.follow_forum(&session, &room).expect("news"));
    core.pump();
    assert!(forum(&core).on);
    assert_eq!(titles(&core).len(), 5);

    block_on(core.set_forum(&session, false).expect("it may be changed"));
    block_on(core.follow_forum(&session, &room).expect("news"));
    assert!(!forum(&core).on);
}

#[test]
fn a_change_the_homeserver_refuses_is_said() {
    let client = client();
    let (core, session) = signed_in_core(&client);
    open(&core, &session, GAMES);
    client.fail_next(Operation::SetForum, "no");
    block_on(core.set_forum(&session, true).expect("it may be changed"));
    let forum = forum(&core);
    assert!(!forum.on && !forum.changing);
    assert!(forum.failure.is_some());
}

#[test]
fn pinned_posts_come_first_whichever_was_read_first() {
    let client = client().with_forum(GAMES).with_pinned(GAMES, &["$maps"]);
    let (core, session) = signed_in_core(&client);
    let room = RoomId::new(GAMES);
    block_on(core.follow_pins(&session, &room).expect("a room"));
    open(&core, &session, GAMES);
    assert_eq!(titles(&core).first().map(String::as_str), Some("Maps"));
    assert!(first(&core, "Maps").pinned);
    assert!(!first(&core, "Mods").pinned);

    let raid = EventId::new("$raid");
    let pin = core.set_pinned(&session, &raid, true);
    assert!(block_on(pin.expect("it may be pinned")));
    block_on(core.follow_pins(&session, &room).expect("news"));
    // The newest pin is the first.
    assert_eq!(titles(&core).get(..2).map(<[_]>::to_vec), Some(vec!["Raid on Friday".to_owned(), "Maps".to_owned()]));
}

#[test]
fn tags_are_taken_off_the_titles_and_told_apart_by_name_only() {
    let items = vec![
        said("a", "[Raid] Friday", 1, None),
        said("b", "[raid] [Help] Which boss?", 2, None),
        said("c", "Hello", 3, None),
    ];
    let client = fake_client()
        .with_room(room_summary(GAMES), items)
        .with_forum(GAMES);
    let (core, session) = signed_in_core(&client);
    open(&core, &session, GAMES);

    assert_eq!(titles(&core), ["Hello", "Which boss?", "Friday"]);
    let forum = forum(&core);
    let names = |tags: &[Arc<str>]| tags.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(names(&forum.tags), ["Help", "raid"]);
    assert_eq!(names(&first(&core, "Which boss?").tags), ["raid", "Help"]);
    assert_eq!(names(&first(&core, "Friday").tags), ["raid"]);
}

#[test]
fn an_answer_for_the_room_before_is_dropped() {
    let (core, session) = signed_in_core(&client().with_forum(GAMES));
    let games = core
        .follow_forum(&session, &RoomId::new(GAMES))
        .expect("a room");
    let chat = core
        .follow_forum(&session, &RoomId::new(CHAT))
        .expect("another");
    assert!(!block_on(games));
    assert!(block_on(chat));
    assert_eq!(forum(&core).room, RoomId::new(CHAT));
}

#[test]
fn signing_out_forgets_the_forum() {
    let (core, session) = in_a_forum();
    let _ended = block_on(core.sign_out(session));
    assert!(core.forum().snapshot().is_none());
}
