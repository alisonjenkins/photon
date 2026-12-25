//! What the call is about, in iced (spec 021 B34).

mod support;

use photon_core::FakeCallCommand;
use photon_iced::call_topic::CallTopicMsg;
use photon_iced::call_topic::SET_TOPIC;
use photon_iced::shell::Message;
use support::{click, client, room, send, settle_hides, settle_shows, shell_with_port, shows};

#[test]
fn the_topic_is_written_beside_the_calls_line_and_taken_away_when_emptied() {
    let (mut shell, port) =
        shell_with_port(client().with_room(room("!general:example.org", "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    assert!(!shows(&shell, SET_TOPIC), "no call is up");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, SET_TOPIC);

    click(&mut shell, SET_TOPIC);
    let typed = |text: &str| Message::CallTopic(CallTopicMsg::Typed(text.to_owned()));
    send(&mut shell, typed("Raid night"));
    click(&mut shell, "Save topic");
    settle_shows(&mut shell, "Raid night");
    assert!(!shows(&shell, "Save topic"), "the field closed");

    click(&mut shell, "Raid night");
    send(&mut shell, typed("Something else"));
    click(&mut shell, "Cancel");
    assert!(shows(&shell, "Raid night"));

    click(&mut shell, "Raid night");
    send(&mut shell, typed(""));
    click(&mut shell, "Save topic");
    settle_hides(&mut shell, "Raid night");
    assert!(shows(&shell, SET_TOPIC));

    let said: Vec<_> = port
        .call_commands()
        .into_iter()
        .filter(|command| matches!(command, FakeCallCommand::Topic(_)))
        .collect();
    let topic = |text: &str| FakeCallCommand::Topic(text.to_owned());
    assert_eq!(said, [topic("Raid night"), topic("")]);
}
