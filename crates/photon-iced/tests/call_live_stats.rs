//! The live connection readout in the iced call (spec 021 B13): off until asked for, opened
//! and closed from the bar, and gone with the call.

mod support;

use photon_core::FakeCore;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::settle_hides;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";

fn in_a_call() -> Shell<FakeCore> {
    let busy = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let (mut shell, _port) = shell_with_port(client().with_room(busy, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    shell
}

#[test]
fn the_bars_control_opens_the_readout_and_closes_it() {
    let mut shell = in_a_call();
    assert!(!shows(&shell, "Measuring…"), "it is off until asked for");

    click(&mut shell, "Show stats");
    settle_shows(&mut shell, "Measuring…");

    click(&mut shell, "Hide stats");
    settle_hides(&mut shell, "Measuring…");
    assert!(shows(&shell, "Show stats"));
}
