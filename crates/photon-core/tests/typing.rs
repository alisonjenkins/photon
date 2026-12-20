//! The composer's typing notices and the message it sends, through `TimelineApi` and
//! `DraftsApi` over the fake port: the core decides when a notice is due, so no GUI keeps its
//! own copy.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::drafts::{DraftEdit, DraftsApi};
use photon_api::timeline::TimelineApi;
use photon_api::{DraftId, EventId, Millis};
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{block_on, fake_client, fake_core, fresh_signed_in, room_summary};

const GENERAL: &str = "!general:example.org";
const OTHER: &str = "!other:example.org";

fn type_into(core: &FakeCore, id: &DraftId, text: &str) {
    core.edit_draft(id, DraftEdit::ReplaceAll(text.to_owned()))
        .expect("the draft takes the text");
}

fn notice(core: &FakeCore, id: &DraftId, now: u64) -> bool {
    core.notice_typing(id, Millis(now)).map(block_on).is_some()
}

#[test]
fn typing_in_the_open_room_starts_a_notice_and_emptying_the_draft_ends_it() {
    let client = fake_client()
        .with_room(room_summary(GENERAL), Vec::new())
        .with_room(room_summary(OTHER), Vec::new());
    let core = fake_core(&client);
    let _session = fresh_signed_in(&core);
    block_on(core.port().open_room(GENERAL.to_owned())).expect("the room opens");
    core.show_room(Some(GENERAL));
    let draft = core.composer_draft_id(GENERAL, None);

    assert!(!notice(&core, &draft, 0), "an empty draft says nothing");
    type_into(&core, &draft, "h");
    assert!(notice(&core, &draft, 0));
    assert_eq!(client.typing_sent(GENERAL), Some(true), "no typing notice");
    assert!(!notice(&core, &draft, 10), "unchanged text says nothing");
    type_into(&core, &draft, "hi");
    assert!(!notice(&core, &draft, 1_000), "too soon to say it again");
    type_into(&core, &draft, "");
    assert!(notice(&core, &draft, 1_000));
    assert_eq!(client.typing_sent(GENERAL), Some(false), "typing did not end");
}

#[test]
fn a_draft_of_a_room_that_is_not_open_says_nothing() {
    let client = fake_client()
        .with_room(room_summary(GENERAL), Vec::new())
        .with_room(room_summary(OTHER), Vec::new());
    let core = fake_core(&client);
    let _session = fresh_signed_in(&core);
    let other = core.composer_draft_id(OTHER, None);
    type_into(&core, &other, "hi");
    assert!(!notice(&core, &other, 0), "no room is open");

    block_on(core.port().open_room(GENERAL.to_owned())).expect("the room opens");
    core.show_room(Some(GENERAL));
    assert!(!notice(&core, &other, 0), "another room is open");
    assert_eq!(client.typing_sent(OTHER), None);
    assert!(
        !notice(&core, &DraftId::SignInHomeserver, 0),
        "a form's draft is no composer"
    );
}

#[test]
fn a_thread_draft_is_sent_to_its_thread_trimmed() {
    let core = fake_core(&fake_client());
    let thread = core.composer_draft_id(GENERAL, Some("$root"));
    type_into(&core, &thread, "  hello there \n");

    let message = core
        .outgoing(&thread)
        .and_then(|out| out.message)
        .expect("something to send");
    assert_eq!(message.body, "hello there");
    assert_eq!(message.thread_root, Some(EventId::new("$root")));
    assert_eq!(message.in_reply_to, None);

    type_into(&core, &thread, " \n");
    assert!(core.outgoing(&thread).is_none(), "blank space sends nothing");
}
