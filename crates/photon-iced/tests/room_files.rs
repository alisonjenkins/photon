//! The files page in the iced window, over the real core and its in-memory back-end.
#![allow(clippy::expect_used)]

mod support;

use photon_api::EventId;
use photon_api::timeline::TimelineApi;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::TimelineItem;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_iced::image_viewer::CLOSE;
use photon_iced::image_viewer::PREVIOUS;
use photon_iced::image_viewer::ViewerMsg;
use photon_iced::room_files::FILES;
use photon_iced::room_files::OLDER;
use photon_iced::room_files::RETRY;
use photon_iced::room_files::RoomFilesMsg;
use photon_iced::room_files::SAVE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";
const CLOSE_FILES: &str = "Close files";

fn sent(at: usize, content: ItemContent) -> TimelineItem {
    let mut item = message_from_bob(&format!("m{at}"), "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = content;
    }
    item
}

fn picture(at: usize) -> TimelineItem {
    let content = ItemContent::Image {
        body: format!("{at}.png"),
        media: Media::plain(&format!("mxc://example.org/{at}")),
        width: Some(32),
        height: Some(16),
        moves: false,
    };
    sent(at, content)
}

/// General open, with twelve pictures the timeline has not loaded and a newer file. The list
/// comes in parts of ten.
fn opened() -> (Shell<FakeCore>, photon_client::fake::FakeClient) {
    let notes = ItemContent::File {
        caption: None,
        name: "notes.txt".to_owned(),
        size: Some(2_400),
        media: Media::plain("mxc://example.org/notes"),
    };
    let client = client()
        .with_room(room(GENERAL, "General"), vec![sent(50, notes)])
        .with_history(GENERAL, (0..12).map(picture).collect())
        .with_room(room(RANDOM, "Random"), Vec::new());
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, client)
}

fn view(shell: &mut Shell<FakeCore>, at: usize) {
    let open = ViewerMsg::OpenFile {
        key: format!("mxc://example.org/{at}").into(),
        name: format!("{at}.png").into(),
    };
    send(shell, Message::Viewer(open));
}

#[test]
fn the_page_lists_files_older_than_the_timeline_and_reads_on() {
    let (mut shell, client) = opened();
    click(&mut shell, FILES);
    for words in ["notes.txt", "2.4 KB", "11.png", SAVE, CLOSE_FILES] {
        assert!(shows(&shell, words), "the page does not show {words:?}");
    }
    assert!(!shows(&shell, "0.png"), "everything came at once");

    client.fail_next(Operation::RoomFiles, "offline");
    send(&mut shell, Message::RoomFiles(RoomFilesMsg::More));
    assert!(!shows(&shell, OLDER) && shows(&shell, RETRY));
    send(&mut shell, Message::RoomFiles(RoomFilesMsg::More));
    assert!(shows(&shell, "0.png"), "the rest did not come");
    assert!(!shows(&shell, OLDER) && !shows(&shell, RETRY));

    click(&mut shell, CLOSE_FILES);
    assert!(!shows(&shell, CLOSE_FILES));
}

#[test]
fn the_viewer_steps_through_the_pages_pictures_and_closes_with_the_page() {
    let (mut shell, _client) = opened();
    click(&mut shell, FILES);
    view(&mut shell, 11);
    // Nine pictures and the notes are listed; the newest picture is the last.
    assert!(shows(&shell, "9 of 9"));
    click(&mut shell, PREVIOUS);
    assert!(shows(&shell, "8 of 9") && shows(&shell, "10.png"));
    click(&mut shell, CLOSE);
    assert!(shows(&shell, CLOSE_FILES), "the page went with the viewer");

    view(&mut shell, 11);
    send(&mut shell, Message::RoomFiles(RoomFilesMsg::Close));
    assert!(!shows(&shell, "9 of 9"), "the viewer outlived its page");
}

#[test]
fn the_page_follows_the_open_room_and_gives_way_to_another_page() {
    let (mut shell, _client) = opened();
    click(&mut shell, FILES);
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "No files have been sent here."));
    click(&mut shell, "Room info");
    assert!(!shows(&shell, CLOSE_FILES), "two pages at once");
    click(&mut shell, FILES);
    assert!(shows(&shell, CLOSE_FILES) && !shows(&shell, "Close room info"));
}

#[test]
fn a_file_leads_to_its_message() {
    let (mut shell, _client) = opened();
    click(&mut shell, FILES);
    let show = RoomFilesMsg::Show(EventId::new("$m3"));
    send(&mut shell, Message::RoomFiles(show));
    send(&mut shell, Message::CoreChanged);
    let shown = shell.core().timeline().snapshot();
    assert!(
        shown.rows.iter().any(|row| row.event_id == Some(EventId::new("$m3"))),
        "the timeline did not go there"
    );
}

#[test]
fn a_file_sent_in_the_clear_has_the_chats_mark() {
    let (mut shell, client) = opened();
    click(&mut shell, FILES);
    assert!(!shows(&shell, "Not encrypted"));
    send(&mut shell, Message::RoomFiles(RoomFilesMsg::Close));
    let mut clear = picture(60);
    if let ItemBody::Event(event) = &mut clear.body {
        event.decryption = Decryption::SentInClear;
    }
    // Only the list has it: it is older than what the timeline shows.
    drop(client.with_history(GENERAL, vec![clear]));
    click(&mut shell, FILES);
    assert!(shows(&shell, "60.png") && shows(&shell, "⚠ Not encrypted"));
}
