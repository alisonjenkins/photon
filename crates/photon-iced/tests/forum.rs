//! A room used as a forum: its posts in place of its messages.

mod support;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_client::ItemBody;
use photon_client::RoomPowers;
use photon_client::RoomSummary;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::forum::AS_CHAT;
use photon_iced::forum::AS_POSTS;
use photon_iced::forum::EVERY_TAG;
use photon_iced::forum::MAKE_CHAT;
use photon_iced::forum::MAKE_FORUM;
use photon_iced::forum::PINNED;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::CLOSE_THREAD;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

fn said(id: &str, body: &str, root: Option<&str>) -> TimelineItem {
    let mut item = message_from_bob(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.thread_root = root.map(ToOwned::to_owned);
    }
    item
}

fn games() -> FakeClient {
    let mut raid = said("raid", "Raid on Friday\nWho comes?", None);
    if let ItemBody::Event(event) = &mut raid.body {
        event.thread_replies = 1;
    }
    let items = vec![
        raid,
        said("maps", "Maps", None),
        said("r1", "me", Some("$raid")),
    ];
    let general = RoomSummary {
        powers: RoomPowers {
            edit_room: true,
            ..RoomPowers::default()
        },
        ..room(GENERAL, "General")
    };
    client().with_room(general, items)
}

fn opened(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn a_forum_shows_its_posts_and_a_press_opens_one() {
    let mut shell = opened(games().with_forum(GENERAL));
    for words in ["Raid on Friday", "Who comes?", "Bob: me", "Maps"] {
        assert!(shows(&shell, words), "{words}");
    }

    click(&mut shell, "Raid on Friday");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, CLOSE_THREAD), "the post did not open");
    assert!(shows(&shell, "me"));

    click(&mut shell, CLOSE_THREAD);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Who comes?"), "the posts did not come back");
}

#[test]
fn what_is_written_starts_a_post() {
    let mut shell = opened(games().with_forum(GENERAL));
    let text = std::sync::Arc::new("Meet up\nWhere?".to_owned());
    let edit = ComposerMsg::Edit(Action::Edit(Edit::Paste(text)));
    send(&mut shell, Message::Composer(edit));
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Meet up"));
    assert!(shows(&shell, "Where?"));
}

#[test]
fn a_forum_can_be_shown_as_a_chat() {
    let mut shell = opened(games().with_forum(GENERAL));
    click(&mut shell, AS_CHAT);
    assert!(shows(&shell, "Raid on Friday\nWho comes?"));
    click(&mut shell, AS_POSTS);
    assert!(shows(&shell, "Who comes?"));
}

#[test]
fn a_chat_becomes_a_forum_and_a_chat_again_in_the_room_panel() {
    let mut shell = opened(games());
    assert!(!shows(&shell, AS_CHAT), "every room is a forum");
    click(&mut shell, "Room info");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Edit");
    click(&mut shell, MAKE_FORUM);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Who comes?"));

    click(&mut shell, MAKE_CHAT);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, AS_CHAT));
}

/// General as a forum with posts of three kinds, "Friday" pinned.
fn tagged() -> Shell<FakeCore> {
    let items = vec![
        said("a", "[Raid] Friday", None),
        said("b", "[Help] No sound", None),
        said("c", "Hello", None),
    ];
    let client = client().with_room(room(GENERAL, "General"), items);
    opened(client.with_forum(GENERAL).with_pinned(GENERAL, &["$a"]))
}

#[test]
fn a_tag_shows_only_its_posts() {
    let mut shell = tagged();
    assert!(shows(&shell, "Friday") && shows(&shell, "No sound"));

    click(&mut shell, "Help");
    assert!(shows(&shell, "No sound"));
    assert!(!shows(&shell, "Friday") && !shows(&shell, "Hello"));

    click(&mut shell, EVERY_TAG);
    assert!(shows(&shell, "Friday") && shows(&shell, "Hello"));
}

#[test]
fn a_new_post_shows_even_when_another_tag_was_picked() {
    let mut shell = tagged();
    click(&mut shell, "Help");
    let text = std::sync::Arc::new("Meet up".to_owned());
    let edit = ComposerMsg::Edit(Action::Edit(Edit::Paste(text)));
    send(&mut shell, Message::Composer(edit));
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Meet up"));
}

#[test]
fn a_pinned_post_says_so() {
    let shell = tagged();
    assert!(shows(&shell, &format!("{PINNED} \u{b7} Raid")));
}

#[test]
fn a_forum_without_tags_has_nothing_to_pick() {
    let shell = opened(games().with_forum(GENERAL));
    assert!(!shows(&shell, EVERY_TAG));
}

#[test]
fn a_pinned_answer_is_in_the_banner_and_pinned_posts_are_not() {
    let pinned = |events: &[&str]| {
        let client = games().with_forum(GENERAL).with_pinned(GENERAL, events);
        shows(&opened(client), "Pinned message")
    };
    assert!(pinned(&["$r1"]));
    assert!(!pinned(&["$maps"]));
}
