//! Constitution II for `TimelineApi`: each method that does work runs in its own span, and no
//! message text reaches a span or an event.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use elementium_observability_test::LogCapture;
use photon_api::Millis;
use photon_api::drafts::{DraftEdit, DraftsApi};
use photon_api::timeline::{MarkRead, OutgoingMessage, TimelineApi};
use photon_core::client_port::RoomsPort;
use support::{
    block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary,
};

const SECRET_BODY: &str = "the-secret-message-text";

#[test]
fn every_method_runs_in_its_own_span_and_none_shows_message_text() {
    let capture = LogCapture::new();
    capture.install_global();
    let room = "!room:example.org";
    let client = fake_client()
        .with_room(
            room_summary(room),
            vec![message_from_other("a", SECRET_BODY)],
        )
        .with_history(room, vec![message_from_other("z", SECRET_BODY)]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");

    core.show_room(Some(room));
    core.pump();
    block_on(core.send(&session, OutgoingMessage::text(SECRET_BODY))).expect("the message is sent");
    core.pump();
    block_on(core.react(&session, &photon_api::EventId::new("$a"), "🎉"))
        .expect("the reaction is sent");
    block_on(core.load_older().expect("history can be asked for"));
    let MarkRead::Send(receipt) = core.mark_read(Millis(0)) else {
        panic!("a receipt was due");
    };
    block_on(receipt);
    let draft = core.composer_draft_id(room, None);
    core.edit_draft(&draft, DraftEdit::ReplaceAll(SECRET_BODY.to_owned()))
        .expect("the draft takes the text");
    block_on(core.notice_typing(&draft, Millis(0)).expect("a typing notice is due"));

    for name in [
        "timeline.show_room",
        "timeline.pump",
        "timeline.send",
        "timeline.react",
        "timeline.load_older",
        "timeline.mark_read",
        "timeline.send_receipt",
        "timeline.notice_typing",
    ] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
    for event in capture.events() {
        assert!(!format!("{event:?}").contains(SECRET_BODY), "{event:?}");
    }
    for span in capture.spans() {
        assert!(!format!("{span:?}").contains(SECRET_BODY), "{span:?}");
    }
}
