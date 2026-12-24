//! Reading a text file in the iced window, over the real core and its in-memory back-end.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::text_file::FAILED;
use photon_iced::text_file::MORE;
use photon_iced::text_file::NOT_TEXT;
use photon_iced::text_file::READ;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const FILE: &str = "mxc://example.org/file";

fn file(name: &str, size: u64) -> TimelineItem {
    let mut item = message_from_bob("f1", "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::File {
            name: name.to_owned(),
            caption: None,
            size: Some(size),
            media: Media::plain(FILE),
        };
    }
    item
}

/// Signed in, with a room open on a file called `name`.
fn opened(name: &str, size: u64) -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(room(GENERAL, "General"), vec![file(name, size)]);
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

#[test]
fn a_text_file_is_read_in_the_window_until_escape() {
    let (mut shell, client) = opened("main.rs", 12);
    client.set_media(FILE, b"fn main() {}".to_vec());
    click(&mut shell, READ);
    assert!(shows(&shell, "fn main() {}"), "the text is not shown");
    assert!(shows(&shell, "Copy"), "it cannot be copied");
    assert!(!shows(&shell, MORE), "a whole file says it goes on");

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "fn main() {}"), "the card stayed open");
}

#[test]
fn a_long_file_says_it_goes_on_and_can_be_saved() {
    let (mut shell, client) = opened("app.log", 9_000);
    client.set_media(FILE, "line\n".repeat(1_800).into_bytes());
    let folder = tempfile::tempdir().expect("temp dir");
    shell
        .core()
        .use_downloads(Some(folder.path().to_owned()), Arc::new(|_| Ok(())));
    click(&mut shell, READ);
    assert!(shows(&shell, MORE), "nothing says the file goes on");

    click(&mut shell, "Save");
    assert!(!shows(&shell, MORE), "the card covers how the save went");
    assert!(shows(&shell, "Saved app.log to Downloads."), "no word of the save");
    let saved = std::fs::read(folder.path().join("app.log")).expect("the saved file");
    assert_eq!(saved.len(), 9_000, "only a part was saved");
}

#[test]
fn a_file_that_is_no_text_or_is_gone_says_so() {
    let (mut shell, client) = opened("notes.txt", 3);
    click(&mut shell, READ);
    assert!(shows(&shell, FAILED), "a missing file says nothing");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));

    client.set_media(FILE, b"\x89PNG".to_vec());
    click(&mut shell, READ);
    assert!(shows(&shell, NOT_TEXT), "a picture was taken for text");
}

#[test]
fn only_a_small_text_file_offers_to_be_read() {
    let (shell, _) = opened("photo.zip", 12);
    assert!(!shows(&shell, READ), "an archive offers to be read");
    let (shell, _) = opened("huge.log", 50_000_000);
    assert!(!shows(&shell, READ), "a huge file offers to be read");
}
