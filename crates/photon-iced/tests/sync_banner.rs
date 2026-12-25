//! The banner that says when the homeserver is not reached, and the restart of a sync that
//! stopped with an error.
#![allow(clippy::expect_used)]

mod support;

use photon_client::SyncStatus;
use photon_iced::shell::Message;
use support::client;
use support::send;
use support::shell;
use support::shows;

const OFFLINE: &str = "Can't reach the homeserver. Reconnecting…";

#[test]
fn an_unreachable_homeserver_shows_until_it_is_back() {
    let client = client();
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    assert!(!shows(&shell, OFFLINE));

    client.set_sync_status(SyncStatus::Offline);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, OFFLINE));
    assert_eq!(client.sync_restarts(), 0, "the SDK goes on by itself");

    client.set_sync_status(SyncStatus::Running);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, OFFLINE));
}

#[test]
fn a_sync_that_stopped_is_started_again() {
    let client = client();
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);

    client.set_sync_status(SyncStatus::Error {
        message: "the homeserver answered 500".to_owned(),
    });
    send(&mut shell, Message::CoreChanged);

    assert_eq!(client.sync_restarts(), 1);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Sync stopped: the homeserver answered 500. Retrying…"));
}
