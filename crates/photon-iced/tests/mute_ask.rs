//! Being asked to mute, and asking (spec 021 B9), through the shell over the fakes.

mod support;

use photon_api::UserId;
use photon_core::call::members::CallMembers;
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_iced::stage::StageMsg;
use photon_platform::call_media::ParticipantId;
use support::{click, client, room, send, settle_hides, settle_shows, shell_with_port};

const ASKED: &str = "amy asks you to mute.";

/// In a call with Amy, who has asked this user to mute.
fn asked() -> (Shell<FakeCore>, FakePort) {
    let general = room("!general:example.org", "General");
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.mute_asks = vec!["@amy:example.org".to_owned()];
    detail.members = CallMembers {
        own: None,
        others: vec![ParticipantId {
            user_id: "@amy:example.org".to_owned(),
            device_id: "AMY".to_owned(),
        }],
    };
    calls.publish_detail(detail);
    settle_shows(&mut shell, ASKED);
    (shell, port)
}

#[test]
fn an_ask_can_be_followed_or_sent_away() {
    let (mut shell, port) = asked();
    click(&mut shell, "Mute me");
    settle_shows(&mut shell, "Muted");
    assert!(port.call_commands().contains(&FakeCallCommand::Microphone { muted: true }));

    let (mut shell, port) = asked();
    click(&mut shell, "Not now");
    settle_hides(&mut shell, ASKED);
    assert!(!port.call_commands().contains(&FakeCallCommand::Microphone { muted: true }));
}

fn asked_amy(port: &FakePort) -> bool {
    let asked = FakeCallCommand::AskToMute {
        user_id: "@amy:example.org".to_owned(),
    };
    port.call_commands().contains(&asked)
}

#[test]
fn asking_a_person_reaches_the_call() {
    let (mut shell, port) = asked();
    let amy = UserId::new("@amy:example.org");
    send(&mut shell, Message::Stage(StageMsg::ToggleMenu(amy)));
    click(&mut shell, "Ask to mute");
    support::settle_until(&mut shell, "the ask", |_| asked_amy(&port));
}
