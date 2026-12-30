//! Picking what to share in Photon's own list, through the shell over the fakes.
#![allow(clippy::expect_used)]

mod support;

use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::share_picker::SCREENS;
use photon_iced::share_picker::TITLE;
use photon_iced::share_picker::WINDOWS;
use photon_platform::PickError;
use photon_platform::ShareSource;
use photon_platform::SourceChooser;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_hides;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

fn screen() -> ShareSource {
    ShareSource::Monitor {
        id: "monitor-1".to_owned(),
        name: "Left display".to_owned(),
    }
}

fn window() -> ShareSource {
    ShareSource::Window {
        id: "window-7".to_owned(),
        title: "Shopping list".to_owned(),
    }
}

/// A signed-in shell whose core shows what the chooser is asked.
fn signed_in() -> (Shell<FakeCore>, SourceChooser) {
    let general = room("!general:example.org", "General");
    let (mut shell, _port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    let chooser = SourceChooser::default();
    shell.core().use_source_chooser(chooser.clone());
    (shell, chooser)
}

fn answer(
    choice: impl Future<Output = Result<ShareSource, PickError>>,
) -> Result<ShareSource, PickError> {
    tokio::runtime::Runtime::new().expect("a runtime").block_on(choice)
}

#[test]
fn a_window_can_be_picked() {
    let (mut shell, chooser) = signed_in();
    let choice = chooser.ask(vec![screen(), window()]);
    settle_shows(&mut shell, TITLE);
    assert!(shows(&shell, SCREENS));
    assert!(shows(&shell, WINDOWS));

    click(&mut shell, "Shopping list");

    settle_hides(&mut shell, TITLE);
    assert_eq!(answer(choice).expect("a choice"), window());
}

#[test]
fn a_kind_with_nothing_to_share_has_no_heading() {
    let (mut shell, chooser) = signed_in();
    let _choice = chooser.ask(vec![screen()]);

    settle_shows(&mut shell, "Left display");

    assert!(shows(&shell, SCREENS));
    assert!(!shows(&shell, WINDOWS));
}

#[test]
fn the_card_can_be_sent_away() {
    let (mut shell, chooser) = signed_in();
    let choice = chooser.ask(vec![screen()]);
    settle_shows(&mut shell, TITLE);
    click(&mut shell, "Cancel");
    settle_hides(&mut shell, TITLE);
    assert!(matches!(answer(choice), Err(PickError::Cancelled)));

    let choice = chooser.ask(vec![screen()]);
    settle_shows(&mut shell, TITLE);
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    settle_hides(&mut shell, TITLE);
    assert!(matches!(answer(choice), Err(PickError::Cancelled)));
}
