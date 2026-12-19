//! Joining, leaving and steering a call from the open room, over the fake call task: no
//! network, no sound device.

mod support;

use elementium_client::CallMember;
use photon_core::FakeCallCommand;
use photon_iced::shell::Message;
use support::{click, client, room, send, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";

fn busy_room() -> elementium_client::RoomSummary {
    elementium_client::RoomSummary {
        call: vec![CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    }
}

#[test]
fn an_open_room_with_a_call_shows_who_is_in_it_and_a_join_button() {
    let (mut shell, _port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Join call"), "no room is open yet");

    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "In the call here: Bob"));
    assert!(shows(&shell, "Join call"));
}

#[test]
fn a_room_with_no_call_still_offers_to_start_one() {
    let (mut shell, _port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "Join call"));
    assert!(!shows(&shell, "In the call here: Bob"));
}

#[test]
fn joining_shows_the_control_bar_and_leaving_takes_it_away() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "In the call."));
    for control in ["Mute", "Camera on", "Share screen", "Leave"] {
        assert!(shows(&shell, control), "no {control:?} control");
    }
    assert!(!shows(&shell, "Join call"), "joined, so Join goes");
    assert_eq!(
        port.call_commands(),
        [FakeCallCommand::Join {
            room_id: GENERAL.to_owned()
        }]
    );

    click(&mut shell, "Leave");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Not in a call."));
    assert!(shows(&shell, "Join call"));
    assert!(!shows(&shell, "Leave"));
    assert_eq!(port.call_commands().last(), Some(&FakeCallCommand::Leave));
}

#[test]
fn each_control_asks_the_core_and_its_label_follows_the_answer() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "Mute");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Unmute"));
    click(&mut shell, "Unmute");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Mute"));

    click(&mut shell, "Camera on");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Camera off"));

    assert!(!shows(&shell, "Share audio"), "nothing is shared yet");
    click(&mut shell, "Share screen");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Stop sharing"));
    assert!(shows(&shell, "Share audio"));

    click(&mut shell, "Share audio");
    click(&mut shell, "Stop sharing");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Share screen"));

    let commands = port.call_commands();
    for wanted in [
        FakeCallCommand::Microphone { muted: true },
        FakeCallCommand::Microphone { muted: false },
        FakeCallCommand::Camera { on: true },
        FakeCallCommand::ShareScreen,
        FakeCallCommand::StopShare,
    ] {
        assert!(
            commands.contains(&wanted),
            "{wanted:?} not asked: {commands:?}"
        );
    }
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, FakeCallCommand::ShareAudio(_))),
        "share audio not asked: {commands:?}"
    );
}

#[test]
fn a_failed_join_says_why_and_offers_join_again() {
    let (mut shell, port) = shell_with_port(client().with_room(busy_room(), Vec::new()));
    port.fail_next_call_join(photon_core::call::state::CallError::SfuUnreachable {
        reason: "down".to_owned(),
    });
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);

    assert!(!shows(&shell, "In the call."));
    assert!(shows(&shell, "Join call"), "the user can try again");
    assert!(!shows(&shell, "Leave"));
}
