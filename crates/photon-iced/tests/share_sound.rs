//! Sharing the sound of an application with no picture (spec 021 B45): the menu beside the share
//! button, and what the others' shares of sound show.

mod support;

use photon_client::CallMember;
use photon_client::RoomSummary;
use photon_core::FakeCallCommand;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::call_bar::SHARE_SOUND_MENU;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";

fn in_a_call() -> (Shell<FakeCore>, FakePort) {
    let busy = RoomSummary {
        call: vec![CallMember {
            user_id: BOB.to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let (mut shell, port) = shell_with_port(client().with_room(busy, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

/// Clicks the caret beside the share button; whether there was one.
fn click_caret(shell: &mut Shell<FakeCore>) -> bool {
    let (found, messages): (bool, Vec<Message>) = {
        let mut ui = iced_test::simulator(shell.view());
        let found = ui.click(iced_test::selector::id(SHARE_SOUND_MENU)).is_ok();
        (found, ui.into_messages().collect())
    };
    for message in messages {
        send(shell, message);
    }
    found
}

#[test]
fn a_sound_is_picked_from_the_menu_and_stops_like_any_share() {
    let (mut shell, port) = in_a_call();
    assert!(click_caret(&mut shell));
    settle_shows(&mut shell, "Fake player");
    assert!(shows(&shell, "Fake browser (paused)"));

    click(&mut shell, "Fake player");
    settle_shows(&mut shell, "You are sharing only the sound of Fake player");
    assert!(!shows(&shell, "Fake browser (paused)"), "a pick closes the menu");
    assert!(!shows(&shell, "Follow active tab"), "there is no window to follow");
    assert!(matches!(
        port.call_commands().last(),
        Some(FakeCallCommand::ShareSound(_))
    ));
    assert!(!click_caret(&mut shell), "one share at a time");

    click(&mut shell, "Stop sharing");
    settle_shows(&mut shell, "Share screen");
    assert_eq!(port.call_commands().last(), Some(&FakeCallCommand::StopShare));
}

#[test]
fn anothers_sound_offers_to_listen_and_to_stop() {
    let (mut shell, port) = in_a_call();
    port.set_call_sound_sharers(&[BOB]);
    settle_shows(&mut shell, "Listen");
    assert!(!shows(&shell, "Watch"));

    click(&mut shell, "Listen");
    settle_shows(&mut shell, "Stop listening");
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::WatchShare {
            user_id: BOB.to_owned(),
            watched: true
        })
    );
}
