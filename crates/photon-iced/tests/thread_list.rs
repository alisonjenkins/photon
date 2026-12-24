//! The list of the open room's threads beside the chat.

mod support;

use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::shell::Shell;
use photon_iced::shell::Message;
use photon_iced::thread_list::CLOSE_THREADS;
use photon_iced::thread_list::MINE;
use photon_iced::thread_list::MORE_THREADS;
use photon_iced::thread_list::NEW_REPLIES;
use photon_iced::thread_list::NO_THREADS;
use photon_iced::thread_list::RETRY_THREADS;
use photon_iced::timeline::CLOSE_THREAD;
use support::USER;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// A message from Bob, or from this account when `own`, in the thread of `root` if any.
fn said(id: &str, body: &str, root: Option<&str>, own: bool) -> TimelineItem {
    let mut item = message_from_bob(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.thread_root = root.map(ToOwned::to_owned);
        if own {
            USER.clone_into(&mut event.sender.user_id);
        }
    }
    item
}

/// Three threads: this account started the one about plans, which Bob answered.
fn threads() -> Vec<TimelineItem> {
    vec![
        said("plans", "plans?", None, true),
        said("films", "films?", None, false),
        said("books", "books?", None, false),
        said("b1", "poetry", Some("$books"), false),
        said("f1", "westerns", Some("$films"), false),
        said("p1", "friday", Some("$plans"), false),
    ]
}

fn opened(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Threads");
    shell
}

#[test]
fn the_list_shows_the_newest_answered_first_and_older_ones_when_asked() {
    let mut shell = opened(client().with_room(room(GENERAL, "General"), threads()));
    assert!(shows(&shell, "Bob: friday"));
    assert!(shows(&shell, "Bob: westerns"));
    assert!(!shows(&shell, "Bob: poetry"));

    click(&mut shell, MORE_THREADS);

    assert!(shows(&shell, "Bob: poetry"));
    assert!(!shows(&shell, MORE_THREADS));
    click(&mut shell, CLOSE_THREADS);
    assert!(!shows(&shell, "Bob: friday"));
}

#[test]
fn a_thread_with_new_replies_says_so_until_it_is_opened() {
    let mut shell = opened(client().with_room(room(GENERAL, "General"), threads()));
    click(&mut shell, MINE);
    assert!(!shows(&shell, "Bob: westerns"), "somebody else's thread is listed");
    assert!(shows(&shell, NEW_REPLIES));

    click(&mut shell, "Bob: friday");
    assert!(shows(&shell, CLOSE_THREAD), "the thread did not open");
    assert!(!shows(&shell, NEW_REPLIES), "it is unread while it is open");
    click(&mut shell, MINE);
    assert!(!shows(&shell, NEW_REPLIES), "it was not marked read");
}

#[test]
fn a_room_without_threads_says_how_to_start_one() {
    let shell = opened(client().with_room(room(GENERAL, "General"), Vec::new()));
    assert!(shows(&shell, NO_THREADS));
}

#[test]
fn a_list_that_fails_can_be_asked_for_again() {
    let client = client().with_room(room(GENERAL, "General"), threads());
    client.fail_next(Operation::Threads, "no");
    let mut shell = opened(client);
    click(&mut shell, RETRY_THREADS);
    assert!(shows(&shell, "Bob: friday"));
}

#[test]
fn a_reply_sent_in_the_clear_has_the_chats_mark() {
    let mut items = threads();
    if let Some(ItemBody::Event(event)) = items.last_mut().map(|item| &mut item.body) {
        event.decryption = Decryption::SentInClear;
    }
    let shell = opened(client().with_room(room(GENERAL, "General"), items));
    assert!(shows(&shell, "⚠ Not encrypted"));
}
