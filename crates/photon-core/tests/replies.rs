//! Replies through the core's `DraftsApi`: each room's draft answers one shown message, the
//! pill's words come from the core, and the reply goes out with the draft's message.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::drafts::{DraftAttachment, DraftEdit, DraftsApi};
use photon_api::timeline::TimelineApi;
use photon_api::{DraftId, EventId, RoomId};
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary};

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

fn open_room() -> FakeCore {
    let client = fake_client();
    let _ = client.clone().with_room(
        room_summary(ROOM),
        vec![
            message_from_other("a", "lunch?"),
            message_from_other("b", "bring the bread\nand butter"),
        ],
    );
    let _ = client.clone().with_room(room_summary(OTHER), Vec::new());
    let core = fake_core(&client);
    let _session = fresh_signed_in(&core);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    core
}

fn composer(room: &str) -> DraftId {
    DraftId::Composer(RoomId::new(room))
}

fn type_into(core: &FakeCore, id: &DraftId, text: &str) {
    core.edit_draft(
        id,
        DraftEdit::Insert {
            at: 0,
            text: text.to_owned(),
        },
    )
    .expect("the text goes in");
}

#[test]
fn replying_names_the_sender_and_the_start_of_their_message() {
    let core = open_room();
    let draft = composer(ROOM);

    let reply = core
        .reply_to(&draft, &EventId::new("$a"))
        .expect("the message is shown");

    assert_eq!(reply.event, EventId::new("$a"));
    assert_eq!(&*reply.label, "Replying to Bob: lunch?");
    assert_eq!(core.reply(&draft), Some(reply));
}

#[test]
fn a_new_reply_takes_the_place_of_the_last_and_shows_only_the_first_line() {
    let core = open_room();
    let draft = composer(ROOM);
    let _ = core.reply_to(&draft, &EventId::new("$a"));

    let reply = core.reply_to(&draft, &EventId::new("$b"));

    let reply = reply.expect("the message is shown");
    assert_eq!(&*reply.label, "Replying to Bob: bring the bread...");
    assert_eq!(core.reply(&draft).map(|reply| reply.event), Some(EventId::new("$b")));
}

#[test]
fn a_message_not_shown_or_a_draft_outside_the_room_takes_no_reply() {
    let core = open_room();
    let event = EventId::new("$a");
    let thread = DraftId::Thread {
        room: RoomId::new(ROOM),
        root: EventId::new("$a"),
    };

    assert_eq!(core.reply_to(&composer(ROOM), &EventId::new("$gone")), None);
    assert_eq!(core.reply_to(&composer(OTHER), &event), None);
    assert_eq!(core.reply_to(&thread, &event), None);
    assert_eq!(core.reply_to(&DraftId::SearchQuery, &event), None);

    for draft in [composer(ROOM), composer(OTHER), thread, DraftId::SearchQuery] {
        assert_eq!(core.reply(&draft), None, "{draft:?} answers a message");
    }
}

#[test]
fn each_room_keeps_its_own_reply() {
    let core = open_room();
    let _ = core.reply_to(&composer(ROOM), &EventId::new("$a"));

    core.show_room(Some(OTHER));
    core.pump();

    assert_eq!(core.reply(&composer(OTHER)), None);
    assert_eq!(
        core.reply(&composer(ROOM)).map(|reply| reply.event),
        Some(EventId::new("$a"))
    );
}

#[test]
fn the_reply_goes_out_with_the_drafts_message() {
    let core = open_room();
    let draft = composer(ROOM);
    type_into(&core, &draft, "yes please");
    let _ = core.reply_to(&draft, &EventId::new("$a"));

    let message = core
        .outgoing(&draft)
        .and_then(|out| out.message)
        .expect("there is text to send");

    assert_eq!(message.in_reply_to, Some(EventId::new("$a")));
    assert_eq!(message.body, "yes please");
}

#[test]
fn a_file_with_no_text_answers_the_message_itself() {
    let core = open_room();
    let draft = composer(ROOM);
    let _ = core.attach(
        &draft,
        DraftAttachment {
            filename: "notes.txt".into(),
            bytes: b"hello".as_slice().into(),
            preview: None,
        },
    );
    let _ = core.reply_to(&draft, &EventId::new("$a"));
    let answers = || {
        let out = core.outgoing(&draft).expect("there is a file to send");
        (
            out.file.and_then(|file| file.in_reply_to),
            out.message.and_then(|message| message.in_reply_to),
        )
    };

    assert_eq!(answers(), (Some(EventId::new("$a")), None));
    type_into(&core, &draft, "here they are");
    assert_eq!(answers(), (None, Some(EventId::new("$a"))));
}

#[test]
fn a_cancelled_reply_is_not_sent() {
    let core = open_room();
    let draft = composer(ROOM);
    type_into(&core, &draft, "yes please");
    let _ = core.reply_to(&draft, &EventId::new("$a"));

    core.cancel_reply(&draft);

    assert_eq!(core.reply(&draft), None);
    let message = core
        .outgoing(&draft)
        .and_then(|out| out.message)
        .expect("there is text to send");
    assert_eq!(message.in_reply_to, None);
}

#[test]
fn a_sent_reply_is_done_unless_another_took_its_place() {
    let core = open_room();
    let draft = composer(ROOM);
    let _ = core.reply_to(&draft, &EventId::new("$a"));
    let _ = core.reply_to(&draft, &EventId::new("$b"));

    core.reply_sent(&draft, &EventId::new("$a"));
    assert_eq!(
        core.reply(&draft).map(|reply| reply.event),
        Some(EventId::new("$b")),
        "a newer reply was dropped"
    );

    core.reply_sent(&draft, &EventId::new("$b"));
    assert_eq!(core.reply(&draft), None);
}
