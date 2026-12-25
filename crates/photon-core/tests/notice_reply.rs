//! Answering a message from its desktop notification, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::app_lock::AppLockApi;
use photon_api::app_lock::PinChange;
use photon_api::app_lock::PinEntry;
use photon_api::drafts::DraftsApi;
use photon_api::notice_reply::NoticeReplyApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::Password;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::NotificationKind;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_platform::fake::FakeSecretStore;
use support::block_on;
use support::fake_client;
use support::room_summary;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";

fn listed() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client().with_room(room_summary(ROOM), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

fn answer(core: &FakeCore, session: &Session<SignedIn>, text: &str) -> bool {
    let kind = NotificationKind::Messages(1);
    block_on(core.reply_to_notice(session, &RoomId::new(ROOM), kind, text.to_owned()))
}

fn draft(core: &FakeCore) -> String {
    core.draft(&DraftId::Composer(RoomId::new(ROOM)))
        .text
        .to_string()
}

#[test]
fn an_answer_goes_to_the_message_the_notice_was_about_and_the_room_is_read() {
    let (core, session, client) = listed();
    client.set_notified(ROOM, false, "$asked");
    assert!(answer(&core, &session, " on my way\n"));

    let sent = core.port().sent_messages();
    assert_eq!(sent.len(), 1);
    let sent = sent.first().expect("one message");
    assert_eq!((&*sent.room_id, &*sent.body), (ROOM, "on my way"));
    assert_eq!(sent.in_reply_to, Some(EventId::new("$asked").to_string()));
    assert_eq!(client.receipts_sent(ROOM), 1);
    assert_eq!(draft(&core), "");
}

#[test]
fn a_command_waits_in_the_message_box() {
    let (core, session, client) = listed();
    for command in ["/leave", "/ban @ana:example.org", "/dance"] {
        assert!(!answer(&core, &session, command));
    }
    assert!(core.port().sent_messages().is_empty());
    assert_eq!(client.receipts_sent(ROOM), 0);
    assert_eq!(draft(&core), "/leave\n/ban @ana:example.org\n/dance");
    assert!(answer(&core, &session, "/shrug"), "that one is a message");
}

#[test]
fn what_could_not_be_sent_waits_in_the_message_box() {
    let (core, session, client) = listed();
    client.fail_next(Operation::SendMessage, "down");
    assert!(!answer(&core, &session, "on my way"));
    assert_eq!(draft(&core), "on my way");
    assert_eq!(client.receipts_sent(ROOM), 0);
}

#[test]
fn nothing_is_sent_while_photon_is_locked() {
    let (core, session, _client) = listed();
    core.use_lock_store(Arc::new(FakeSecretStore::default()));
    core.ask_pin(PinChange::Set);
    let pin = || Password::new("2468".to_owned());
    let entry = PinEntry {
        current: Password::new(String::new()),
        new: pin(),
        repeat: pin(),
    };
    block_on(core.save_pin(entry).expect("the PIN is saved"));
    assert!(core.lock_app());
    assert!(!answer(&core, &session, "I am not Ana"));
    assert!(core.port().sent_messages().is_empty());
    assert_eq!(draft(&core), "I am not Ana");
}

#[test]
fn an_empty_answer_is_nothing() {
    let (core, session, _client) = listed();
    assert!(!answer(&core, &session, "  "));
    assert_eq!(draft(&core), "");
}
