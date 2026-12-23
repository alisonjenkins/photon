//! A call can take the whole window: its chat folds away, and comes back with one press.

mod support;

use photon_core::FakeCore;
use photon_iced::shell::Shell;
use support::{click, client, message_from_bob, room, settle_hides, settle_shows, shell_with_port, shows};

/// Signed in and in the call of a room with one message.
fn in_a_call() -> Shell<FakeCore> {
    let general = room("!general:example.org", "General");
    let (mut shell, _port) = shell_with_port(client().with_room(
        general,
        vec![message_from_bob("m1", "hello")],
    ));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Video call");
    assert!(!shows(&shell, "Hide chat"), "no call to give the window to");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "In the call.");
    shell
}

#[test]
fn hiding_the_chat_leaves_the_call_and_the_way_back() {
    let mut shell = in_a_call();
    assert!(shows(&shell, "hello"));
    click(&mut shell, "Hide chat");
    settle_hides(&mut shell, "hello");
    for left in ["Leave", "Open rooms", "Settings"] {
        assert!(shows(&shell, left), "{left} went with the chat");
    }
    click(&mut shell, "Show chat");
    settle_shows(&mut shell, "hello");
    assert!(shows(&shell, "Hide chat"));
}

#[test]
fn leaving_the_call_brings_the_chat_back() {
    let mut shell = in_a_call();
    click(&mut shell, "Hide chat");
    settle_hides(&mut shell, "hello");
    click(&mut shell, "Leave");
    settle_shows(&mut shell, "hello");
    assert!(!shows(&shell, "Show chat") && !shows(&shell, "Hide chat"));
}
