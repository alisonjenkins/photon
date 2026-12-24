//! The card of past calls (spec 021 C1): it lists a call that was turned down and calls back.

mod support;

use std::time::Duration;

use photon_api::RoomId;
use photon_client::{CallAlert, CallIntent, CallMember, CallNotification};
use photon_core::FakeCallCommand;
use photon_iced::past_calls::{CALLS, CLEAR, NONE};
use photon_iced::shell::Message;
use support::{click, client, room, send, settle_until, shell_with_port, shows, sign_in};

const DM: &str = "!dm:example.org";
const DECLINED: &str = "Declined voice call";

#[test]
fn a_call_that_was_turned_down_is_listed_and_called_back() {
    let client = client().with_room(room(DM, "Bob Smith"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, CALLS);
    assert!(shows(&shell, NONE));
    click(&mut shell, "Close");
    assert!(!shows(&shell, NONE));

    port.deliver_call_alert(CallAlert::Started(CallNotification {
        room_id: DM.to_owned(),
        room_name: "Bob Smith".to_owned(),
        notification_id: "$ring".to_owned(),
        caller: CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bobby".to_owned()),
            avatar: None,
        },
        ring: true,
        direct: true,
        by_name: false,
        intent: CallIntent::Audio,
        rings_for: Duration::from_mins(10),
    }));
    drop(shell.update(Message::CoreChanged));
    click(&mut shell, "Decline");
    click(&mut shell, CALLS);
    assert!(shows(&shell, DECLINED));

    click(&mut shell, "Call");
    assert!(!shows(&shell, CLEAR), "the card is closed");
    assert_eq!(shell.gui().open_room_id(), Some(&RoomId::new(DM)));
    settle_until(&mut shell, "the call is joined", |_| {
        port.call_commands()
            .iter()
            .any(|command| matches!(command, FakeCallCommand::Join { room_id } if room_id == DM))
    });
}
