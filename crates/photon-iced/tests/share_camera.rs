//! Sharing a second camera beside the user's own (spec 021 B46), from the share menu.

#![allow(clippy::expect_used)]

mod support;

use photon_core::FakeCallCommand;
use photon_core::FakeCore;
use photon_iced::call_bar::SHARE_MENU;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

/// Clicks the caret beside the share button; whether there was one.
fn click_caret(shell: &mut Shell<FakeCore>) -> bool {
    let (found, messages): (bool, Vec<Message>) = {
        let mut ui = iced_test::simulator(shell.view());
        let found = ui.click(iced_test::selector::id(SHARE_MENU)).is_ok();
        (found, ui.into_messages().collect())
    };
    for message in messages {
        send(shell, message);
    }
    found
}

#[test]
fn a_second_camera_is_picked_from_the_menu_and_stops_like_any_share() {
    let (mut shell, port) =
        shell_with_port(client().with_room(room("!general:example.org", "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "Share screen");

    assert!(click_caret(&mut shell), "no menu beside the share button");
    settle_shows(&mut shell, "Fake capture card");
    click(&mut shell, "Fake capture card");
    settle_shows(&mut shell, "Stop sharing");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::ShareCamera("fake-cam-2".to_owned()))
    );
    assert!(shows(&shell, "You are sharing camera Fake capture card, with no audio"));
    assert!(!shows(&shell, "Follow active tab"), "a camera has no tab");
    assert!(!click_caret(&mut shell), "there is nothing to cut or to pick");

    click(&mut shell, "Stop sharing");
    settle_shows(&mut shell, "Share screen");
    assert_eq!(port.call_commands().last(), Some(&FakeCallCommand::StopShare));
}
