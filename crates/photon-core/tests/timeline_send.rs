//! Sending through the core's `TimelineApi`: what reaches the client port, and how the core
//! records the outcome so a GUI keeps no state of its own about it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_client::fake::Operation;
use photon_api::drafts::{MentionSpan, MentionTarget};
use photon_api::session::{Session, SignedIn};
use photon_api::timeline::{OutgoingMessage, OutgoingStatus, TimelineApi, TimelineError};
use photon_api::{EventId, UserId};
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{block_on, fake_client, fake_core, fresh_signed_in, room_summary};

const ROOM: &str = "!room:example.org";

fn open_room() -> (
    FakeCore,
    photon_client::fake::FakeClient,
    Session<SignedIn>,
) {
    let client = fake_client();
    let _ = client.clone().with_room(room_summary(ROOM), Vec::new());
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    (core, client, session)
}

fn outgoing(core: &FakeCore) -> OutgoingStatus {
    core.timeline().snapshot().outgoing.clone()
}

#[test]
fn a_thread_root_a_reply_and_mentions_reach_the_port() {
    let (core, _, session) = open_room();
    let message = OutgoingMessage {
        body: "hi @bob".to_owned(),
        thread_root: Some(EventId::new("$root")),
        in_reply_to: Some(EventId::new("$other")),
        mentions: vec![MentionSpan {
            start: 3,
            end: 7,
            target: MentionTarget::User(UserId::new("@bob:example.org")),
        }],
        ..OutgoingMessage::default()
    };

    block_on(core.send(&session, message)).expect("the message is sent");

    let sent = core.port().sent_messages();
    assert_eq!(sent.len(), 1);
    let sent = sent.first().expect("one message");
    assert_eq!(sent.room_id, ROOM);
    assert_eq!(sent.body, "hi @bob");
    assert_eq!(sent.thread_root.as_deref(), Some("$root"));
    assert_eq!(sent.in_reply_to.as_deref(), Some("$other"));
    assert_eq!(
        sent.mentions
            .iter()
            .map(|m| (m.target.clone(), m.start, m.end))
            .collect::<Vec<_>>(),
        [(
            photon_client::MentionTarget::User("@bob:example.org".to_owned()),
            3,
            7
        )]
    );
}

#[test]
fn a_send_is_pending_until_it_resolves_then_counted() {
    let (core, _, session) = open_room();
    assert_eq!(outgoing(&core), OutgoingStatus::default());

    let sending = core.send(&session, OutgoingMessage::text("one"));
    assert_eq!(outgoing(&core).pending, 1);

    block_on(sending).expect("the message is sent");
    assert_eq!(
        outgoing(&core),
        OutgoingStatus {
            pending: 0,
            sent: 1,
            error: None
        }
    );
}

#[test]
fn a_failed_send_records_why_and_a_later_success_clears_it() {
    let (core, client, session) = open_room();
    client.fail_next(Operation::SendMessage, "boom");

    let failed = block_on(core.send(&session, OutgoingMessage::text("one")));
    assert_eq!(
        failed,
        Err(TimelineError::Failed {
            operation: "Sending the message"
        })
    );
    let status = outgoing(&core);
    assert_eq!((status.pending, status.sent), (0, 0));
    assert!(status.error.is_some());

    let sending = core.send(&session, OutgoingMessage::text("two"));
    assert!(
        outgoing(&core).error.is_some(),
        "asking again keeps the error"
    );
    block_on(sending).expect("the message is sent");
    assert_eq!(
        outgoing(&core),
        OutgoingStatus {
            pending: 0,
            sent: 1,
            error: None
        }
    );
}

#[test]
fn sends_made_together_all_reach_the_port_in_order() {
    let (core, _, session) = open_room();

    let first = core.send(&session, OutgoingMessage::text("one"));
    let second = core.send(&session, OutgoingMessage::text("two"));
    let third = core.send(&session, OutgoingMessage::text("three"));

    let bodies = |core: &FakeCore| {
        core.port()
            .sent_messages()
            .into_iter()
            .map(|m| m.body)
            .collect::<Vec<_>>()
    };
    assert_eq!(bodies(&core), ["one", "two", "three"]);
    assert_eq!(outgoing(&core).pending, 3);

    block_on(first).expect("sent");
    block_on(second).expect("sent");
    block_on(third).expect("sent");
    core.pump();
    assert_eq!(outgoing(&core).sent, 3);
    assert_eq!(outgoing(&core).pending, 0);
    let echoes: Vec<_> = core
        .timeline()
        .snapshot()
        .rows
        .iter()
        .map(|row| row.body.to_string())
        .collect();
    assert_eq!(echoes, ["one", "two", "three"]);
}

#[test]
fn a_send_dropped_before_it_runs_is_no_longer_pending() {
    let (core, _, session) = open_room();

    let sending = core.send(&session, OutgoingMessage::text("one"));
    assert_eq!(outgoing(&core).pending, 1);
    drop(sending);

    assert_eq!(outgoing(&core), OutgoingStatus::default());
}
