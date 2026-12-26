//! A thread kept open on its own while other rooms are read.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::forward::ForwardApi;
use photon_api::leave::LeaveApi;
use photon_api::media::MediaApi;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::media::PictureState;
use photon_api::report::ReportApi;
use photon_api::room_menu::RoomMenuApi;
use photon_api::rooms::RoomsApi;
use photon_api::rooms::UnreadBadge;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::source::SourceApi;
use photon_api::source::SourceState;
use photon_api::thread_window::ThreadWindowApi;
use photon_api::timeline::FileToSend;
use photon_api::timeline::MessageStyle;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::SendFileFailed;
use photon_api::timeline::TimelineApi;
use photon_api::timeline::TimelineError;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!plans:example.org";
const OTHER: &str = "!other:example.org";

fn message(body: &str) -> OutgoingMessage {
    OutgoingMessage {
        body: body.to_owned(),
        thread_root: None,
        in_reply_to: None,
        mentions: Vec::new(),
        style: MessageStyle::Markdown,
    }
}

/// A core with the thread of `$root`, "plans?" and "friday", open in [`ROOM`].
fn in_a_thread() -> (FakeCore, Session<SignedIn>) {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let mut reply = message_from_other("r", "friday");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$root".to_owned());
    }
    let items = vec![message_from_other("root", "plans?"), reply];
    let _ = client
        .with_room(room_summary(ROOM), items)
        .with_room(room_summary(OTHER), vec![message_from_other("o", "hello")]);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    core.poll_room_list(&session);
    show(&core, ROOM);
    block_on(core.open_thread(&session, &EventId::new("$root"))).expect("the thread opens");
    (core, session)
}

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(room));
    core.pump();
}

fn kept(core: &FakeCore) -> Vec<String> {
    let rows = core.kept_thread().snapshot().rows.to_vec();
    rows.iter().map(|row| row.body.to_string()).collect()
}

#[test]
fn a_kept_thread_leaves_the_room_and_stays_when_another_opens() {
    let (core, _) = in_a_thread();
    core.pump();

    assert!(core.keep_thread());

    assert_eq!(core.thread().snapshot().root, None);
    show(&core, OTHER);
    let vm = core.kept_thread().snapshot();
    assert_eq!(vm.room, Some(RoomId::new(ROOM)));
    assert_eq!(vm.root, Some(EventId::new("$root")));
    assert_eq!(kept(&core), ["plans?", "friday"]);
}

#[test]
fn a_reply_reaches_the_kept_thread_from_another_room() {
    let (core, session) = in_a_thread();
    core.pump();
    core.keep_thread();
    show(&core, OTHER);

    let sent = block_on(core.send_to_kept_thread(&session, message("saturday")));
    core.pump();

    assert_eq!(sent, Ok(()));
    assert_eq!(kept(&core), ["plans?", "friday", "saturday"]);
    assert_eq!(core.timeline().snapshot().rows.len(), 1);
}

fn file() -> FileToSend {
    FileToSend {
        filename: "plan.txt".to_owned(),
        bytes: b"at noon".to_vec(),
        caption: None,
        thread_root: None,
        in_reply_to: None,
    }
}

#[test]
fn a_file_reaches_the_kept_thread_from_another_room() {
    let (core, session) = in_a_thread();
    core.pump();
    core.keep_thread();
    show(&core, OTHER);

    let sent = block_on(core.send_file_to_kept_thread(&session, file()));
    core.pump();

    assert_eq!(sent, Ok(()));
    assert_eq!(core.kept_thread().snapshot().rows.len(), 3);
    assert_eq!(core.timeline().snapshot().rows.len(), 1, "it went to the open room");
}

#[test]
fn with_no_thread_kept_a_file_goes_nowhere() {
    let (core, session) = in_a_thread();
    core.pump();

    let sent = block_on(core.send_file_to_kept_thread(&session, file()));

    assert_eq!(sent, Err(SendFileFailed::NoRoomOpen));
}

#[test]
fn a_thread_still_loading_is_not_kept() {
    let (core, _) = in_a_thread();

    assert!(!core.keep_thread());

    assert_eq!(core.thread().snapshot().root, Some(EventId::new("$root")));
    assert_eq!(core.kept_thread().snapshot().root, None);
}

#[test]
fn with_no_thread_open_the_kept_one_stays() {
    let (core, _) = in_a_thread();
    core.pump();
    core.keep_thread();

    assert!(!core.keep_thread());

    assert_eq!(kept(&core), ["plans?", "friday"]);
}

#[test]
fn letting_go_of_the_thread_ends_it() {
    let (core, session) = in_a_thread();
    core.pump();
    core.keep_thread();

    core.let_go_of_thread();
    let sent = block_on(core.send_to_kept_thread(&session, message("saturday")));
    core.pump();

    assert_eq!(sent, Err(TimelineError::NoRoomOpen));
    assert_eq!(core.kept_thread().snapshot().room, None);
    assert!(kept(&core).is_empty());
}

#[test]
fn leaving_its_room_ends_the_kept_thread_and_leaving_another_does_not() {
    let (core, session) = in_a_thread();
    core.pump();
    core.keep_thread();
    show(&core, OTHER);
    let leave = |room: &str| {
        let check = core.ask_leave(&session, RoomId::new(room));
        block_on(check.expect("the card opens"));
        block_on(core.confirm_leave(&session).expect("it leaves")).expect("left");
    };

    leave(OTHER);
    assert!(core.kept_thread().snapshot().root.is_some());

    leave(ROOM);
    assert_eq!(core.kept_thread().snapshot().root, None);
}

#[test]
fn a_message_of_the_kept_thread_is_acted_on_from_another_room() {
    let (core, session) = in_a_thread();
    core.pump();
    assert!(core.keep_thread());
    show(&core, OTHER);
    let reply = EventId::new("$r");

    block_on(core.react(&session, &reply, "👍")).expect("reacts in the thread's room");
    core.pump();

    let rows = core.kept_thread().snapshot().rows.to_vec();
    let reactions: Vec<_> = rows.iter().map(|row| row.reactions.len()).collect();
    assert_eq!(reactions, [0, 1]);
    assert!(core.open_forward(&reply), "it cannot be forwarded");
    assert!(core.open_report(&reply), "it cannot be reported");
    block_on(core.open_source(&session, &reply).expect("a room to ask"));
    let source = core.source().snapshot().as_ref().clone();
    let state = source.expect("the source is open").state;
    assert!(matches!(state, SourceState::Ready { .. }), "{state:?}");
    let other = EventId::new("$o");
    block_on(core.react(&session, &other, "👍")).expect("reacts in the open room");
}

/// Fetched as the thread has it, with the sender's thumbnail and the key to an encrypted one,
/// and not as plain media made from its address.
#[test]
fn a_picture_in_the_kept_thread_is_found_from_another_room() {
    let full = "mxc://example.org/full";
    let thumb = "mxc://example.org/thumb";
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    let mut reply = message_from_other("r", "a picture");
    if let ItemBody::Event(event) = &mut reply.body {
        event.thread_root = Some("$root".to_owned());
        event.content = ItemContent::Image {
            body: "a picture".to_owned(),
            media: Media::plain_with_thumbnail(full, thumb),
            width: None,
            height: None,
            moves: false,
        };
    }
    // Only the thumbnail can be fetched, and only who knows of it asks for it.
    client.set_media(thumb, png());
    let _ = client
        .with_room(room_summary(ROOM), vec![message_from_other("root", "plans?"), reply])
        .with_room(room_summary(OTHER), Vec::new());
    show(&core, ROOM);
    block_on(core.open_thread(&session, &EventId::new("$root"))).expect("the thread opens");
    core.pump();
    core.keep_thread();
    show(&core, OTHER);

    let picture = core.picture(&MediaKey::new(Arc::from(full)), PictureSize::Thumbnail);
    block_on(picture.load.expect("a load"));

    let state = picture.state.snapshot();
    assert!(matches!(*state, PictureState::Ready { .. }), "{state:?}");
}

fn png() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a picture");
    bytes.into_inner()
}

/// Whether [`ROOM`]'s row says that it has unread threads, once what the client has is read.
fn threads_waiting(core: &FakeCore, session: &Session<SignedIn>) -> u32 {
    core.poll_room_list(session);
    let rows = core.room_list().snapshot();
    let row = rows.iter().find(|row| row.id.as_str() == ROOM);
    row.expect("the room is listed").unread_threads
}

fn friday_in(core: &FakeCore, id: &str) {
    core.port().deliver_reply(ROOM, "$root", message_from_other(id, "or friday"));
    core.port().mark_thread_unread(ROOM, "$root");
    core.pump();
}

#[test]
fn a_reply_in_a_thread_marks_the_room_until_the_open_thread_is_read() {
    let (core, session) = in_a_thread();
    core.pump();
    assert_eq!(threads_waiting(&core, &session), 0);

    friday_in(&core, "later");

    assert_eq!(threads_waiting(&core, &session), 1);
    let rows = core.room_list().snapshot();
    let row = rows.iter().find(|row| row.id.as_str() == ROOM);
    assert_eq!(row.map(|row| row.unread), Some(UnreadBadge::Dot));

    block_on(core.mark_thread_read().expect("there is something to read"));
    assert_eq!(threads_waiting(&core, &session), 0);
    assert!(core.mark_thread_read().is_none(), "marked twice");
}

#[test]
fn a_reply_in_the_kept_thread_is_read_there() {
    let (core, session) = in_a_thread();
    core.pump();
    core.keep_thread();
    show(&core, OTHER);
    friday_in(&core, "later");
    assert_eq!(threads_waiting(&core, &session), 1);

    assert!(core.mark_thread_read().is_none(), "no thread is open");
    block_on(core.mark_kept_thread_read().expect("there is something to read"));

    assert_eq!(threads_waiting(&core, &session), 0);
}

#[test]
fn a_thread_is_read_in_private_while_read_receipts_are_off() {
    let (core, session) = in_a_thread();
    core.edit_setting("privacy", "read_receipts", Edit::Toggle(false))
        .expect("the page takes it");
    core.pump();
    let _ = core.port().take_requests();

    friday_in(&core, "later");
    block_on(core.mark_thread_read().expect("there is something to read"));
    block_on(core.open_thread(&session, &EventId::new("$root"))).expect("the thread opens");

    let requests = core.port().take_requests();
    assert!(!requests.contains(&"mark_thread_read"), "{requests:?}");
    let private = requests.iter().filter(|name| **name == "mark_thread_read privately");
    assert_eq!(private.count(), 2, "{requests:?}");
}

#[test]
fn marking_the_room_read_reads_its_threads() {
    let (core, session) = in_a_thread();
    core.pump();
    friday_in(&core, "later");
    assert_eq!(threads_waiting(&core, &session), 1);

    core.open_room_menu(&RoomId::new(ROOM));
    block_on(core.mark_room_read(&session).expect("it asks"));

    assert_eq!(threads_waiting(&core, &session), 0);
}
