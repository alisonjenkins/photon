//! The list of a room's files, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::room_files::RoomFilesApi;
use photon_api::room_files::RoomFilesState;
use photon_api::room_files::RoomFilesVm;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::Attachment;
use photon_api::timeline::TrustIssue;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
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
const PLANS: &str = "!plans:example.org";

fn file(at: usize) -> TimelineItem {
    let mut item = message_from_other(&format!("f{at}"), "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::File {
            name: format!("{at}.txt"),
            size: Some(3),
            caption: None,
            media: Media::plain(&format!("mxc://example.org/{at}")),
        };
    }
    item
}

/// Twelve files in the games room, which come in parts of ten, and one in the other.
fn signed_in() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let mut games: Vec<_> = (0..12).map(file).collect();
    games.push(message_from_other("said", "no file"));
    let client = fake_client()
        .with_room(room_summary(GAMES), games)
        .with_room(room_summary(PLANS), vec![file(99)]);
    let (core, session) = signed_in_core(&client);
    (core, session, client)
}

fn list(core: &FakeCore) -> RoomFilesVm {
    let vm = core.room_files().snapshot();
    vm.as_ref().clone().unwrap_or_else(|| panic!("closed"))
}

fn names(vm: &RoomFilesVm) -> Vec<String> {
    vm.files
        .iter()
        .map(|file| match &file.attachment {
            Attachment::File { name, .. } => name.to_string(),
            other => panic!("not a file: {other:?}"),
        })
        .collect()
}

#[test]
fn the_list_is_read_in_parts_to_its_end() {
    let (core, session, _client) = signed_in();
    let first = core.open_room_files(&session, &RoomId::new(GAMES));
    assert_eq!(list(&core).state, RoomFilesState::Reading);
    assert!(
        core.more_room_files(&session).is_none(),
        "a second part was asked for while the first is read"
    );
    block_on(first);
    let vm = list(&core);
    assert_eq!((vm.files.len(), vm.state), (10, RoomFilesState::More));
    assert_eq!(names(&vm).first().map(String::as_str), Some("11.txt"));
    assert!(vm.files.iter().all(|file| file.when.contains(", ")));

    block_on(core.more_room_files(&session).expect("there is more"));
    let vm = list(&core);
    assert_eq!((vm.files.len(), vm.state), (12, RoomFilesState::All));
    assert_eq!(names(&vm).last().map(String::as_str), Some("0.txt"));
    assert!(core.more_room_files(&session).is_none(), "read past the end");
}

#[test]
fn a_part_that_fails_is_said_and_can_be_asked_for_again() {
    let (core, session, client) = signed_in();
    block_on(core.open_room_files(&session, &RoomId::new(GAMES)));
    client.fail_next(Operation::RoomFiles, "offline");
    block_on(core.more_room_files(&session).expect("there is more"));
    let vm = list(&core);
    assert_eq!((vm.files.len(), vm.state), (10, RoomFilesState::Failed));
    block_on(core.more_room_files(&session).expect("it can be tried again"));
    assert_eq!(list(&core).files.len(), 12);
}

#[test]
fn a_late_part_does_not_reach_another_list_or_a_closed_one() {
    let (core, session, _client) = signed_in();
    let late = core.open_room_files(&session, &RoomId::new(GAMES));
    let plans = core.open_room_files(&session, &RoomId::new(PLANS));
    block_on(late);
    assert_eq!(list(&core).files.len(), 0);
    block_on(plans);
    assert_eq!(names(&list(&core)), ["99.txt"]);

    let late = core.open_room_files(&session, &RoomId::new(GAMES));
    core.close_room_files();
    block_on(late);
    assert!(core.room_files().snapshot().is_none(), "it opened again");
}

#[test]
fn signing_out_closes_the_list() {
    let (core, session, _client) = signed_in();
    block_on(core.open_room_files(&session, &RoomId::new(GAMES)));
    drop(core.sign_out(session));
    assert!(core.room_files().snapshot().is_none());
}

#[test]
fn a_file_sent_in_the_clear_is_marked_as_the_chat_marks_it() {
    let mut clear = file(1);
    if let ItemBody::Event(event) = &mut clear.body {
        event.decryption = Decryption::SentInClear;
    }
    let client = fake_client().with_room(room_summary(GAMES), vec![file(0), clear]);
    let (core, session) = signed_in_core(&client);
    block_on(core.open_room_files(&session, &RoomId::new(GAMES)));
    let marks: Vec<_> = list(&core).files.iter().map(|file| file.trust).collect();
    assert_eq!(marks, [Some(TrustIssue::NotEncrypted), None]);
}

#[test]
fn videos_and_voice_messages_are_listed_too() {
    let sent = |id: &str, content: ItemContent| {
        let mut item = message_from_other(id, "");
        if let ItemBody::Event(event) = &mut item.body {
            event.content = content;
        }
        item
    };
    let video = ItemContent::Video {
        name: "trip.mp4".to_owned(),
        caption: None,
        size: Some(3),
        media: Media::plain("mxc://example.org/trip"),
        width: None,
        height: None,
        length: None,
    };
    let voice = ItemContent::Voice {
        name: "hello.ogg".to_owned(),
        size: Some(3),
        media: Media::plain("mxc://example.org/hello"),
        length: None,
        loudness: Vec::new(),
    };
    let client = fake_client().with_room(
        room_summary(GAMES),
        vec![sent("voice", voice), sent("video", video)],
    );
    let (core, session) = signed_in_core(&client);
    block_on(core.open_room_files(&session, &RoomId::new(GAMES)));
    let files = list(&core).files;
    assert!(matches!(files[0].attachment, Attachment::Video { .. }));
    assert!(matches!(files[1].attachment, Attachment::Voice { .. }));
}
