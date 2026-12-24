//! The list of a room's threads, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::thread_list::ThreadListApi;
use photon_api::thread_list::ThreadListVm;
use photon_api::timeline::TrustIssue;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::TimelineItem;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";

fn reply(id: &str, body: &str, root: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.thread_root = Some(root.to_owned());
    }
    item
}

fn signed_in() -> (FakeCore, Session<SignedIn>) {
    let items = vec![
        message_from_other("a", "first\nand more"),
        message_from_other("b", "second"),
        message_from_other("c", "third"),
        reply("c1", "to third", "$c"),
        reply("b1", "to second", "$b"),
        reply("a1", "to first", "$a"),
        reply("a2", "again", "$a"),
    ];
    let client = fake_client().with_room(room_summary(GAMES), items);
    signed_in_core(&client)
}

fn list(core: &FakeCore) -> ThreadListVm {
    let vm = core.thread_list().snapshot();
    vm.as_ref().clone().unwrap_or_else(|| panic!("closed"))
}

fn roots(core: &FakeCore) -> Vec<String> {
    let list = list(core);
    list.threads.iter().map(|row| row.root.to_string()).collect()
}

#[test]
fn a_list_opens_loading_and_reads_on_page_by_page() {
    let (core, session) = signed_in();
    let page = core.list_threads(&session, RoomId::new(GAMES), false);
    assert!(list(&core).loading);
    assert!(core.more_threads().is_none(), "asked while a page is on its way");
    block_on(page);
    assert_eq!(roots(&core), ["$a", "$b"]);
    let first = list(&core).threads.first().cloned().expect("a thread");
    assert_eq!(&*first.text, "first...");
    assert_eq!(&*first.replies, "2 replies");
    assert!(!first.unread, "a thread this account is not in is unread");

    block_on(core.more_threads().expect("there is more"));
    assert_eq!(roots(&core), ["$a", "$b", "$c"]);
    assert!(core.more_threads().is_none());
}

#[test]
fn a_page_for_a_list_closed_since_opens_nothing() {
    let (core, session) = signed_in();
    let page = core.list_threads(&session, RoomId::new(GAMES), false);
    core.close_thread_list();
    block_on(page);
    assert!(core.thread_list().snapshot().is_none());
}

#[test]
fn signing_out_closes_the_list() {
    let (core, session) = signed_in();
    block_on(core.list_threads(&session, RoomId::new(GAMES), false));
    let _ended = block_on(core.sign_out(session));
    assert!(core.thread_list().snapshot().is_none());
}

#[test]
fn messages_sent_in_the_clear_are_marked_as_the_chat_marks_them() {
    let clear = |mut item: TimelineItem| {
        if let ItemBody::Event(event) = &mut item.body {
            event.decryption = Decryption::SentInClear;
        }
        item
    };
    let mut deleted = clear(message_from_other("b", ""));
    if let ItemBody::Event(event) = &mut deleted.body {
        event.content = ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        };
    }
    let items = vec![
        message_from_other("a", "first"),
        deleted,
        reply("b1", "to second", "$b"),
        clear(reply("a1", "to first", "$a")),
    ];
    let client = fake_client().with_room(room_summary(GAMES), items);
    let (core, session) = signed_in_core(&client);
    block_on(core.list_threads(&session, RoomId::new(GAMES), false));
    let marks: Vec<_> = list(&core)
        .threads
        .iter()
        .map(|row| (row.trust, row.latest_trust))
        .collect();
    assert_eq!(marks, [(None, Some(TrustIssue::NotEncrypted)), (None, None)]);
}
