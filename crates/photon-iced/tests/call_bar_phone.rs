//! The call bar in a window as narrow as a phone's.
#![allow(clippy::panic)]

mod phone_bar;
mod support;

use iced::{Size, window};
use photon_api::calls::{CallStatus, CallVm, MicrophoneTrouble};
use photon_api::recording::Recording;
use photon_core::{FakeCore, FakePort};
use photon_iced::call_bar::BarMenu;
use photon_iced::panels::PanelMsg;
use photon_iced::phone::{Bars, Phone};
use photon_iced::shell::{Message, Shell};
use support::{click, client, has_button, room, says, send, settle_shows, shell_with_port};

const UPRIGHT: Size = Size::new(411.0, 850.0);
const MORE: &str = "More in this call";

fn in_a_call() -> (Shell<FakeCore>, FakePort) {
    let busy = photon_client::RoomSummary {
        call: vec![photon_client::CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room("!general:example.org", "General")
    };
    let (shell, port) = shell_with_port(client().with_room(busy, Vec::new()));
    let mut shell = shell.with_phone(Phone::new(Bars::default, || {}));
    send(&mut shell, Message::Panels(PanelMsg::Resized(UPRIGHT)));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "Leave");
    (shell, port)
}

#[test]
fn the_bar_fits() {
    phone_bar::fits();
}

#[test]
fn what_is_going_on_shows_with_the_sheet_closed() {
    phone_bar::warns();
}

#[test]
fn trouble_with_the_microphone_is_in_words() {
    for (trouble, words) in [
        (MicrophoneTrouble::Noisy, "The others hear steady noise from your microphone."),
        (MicrophoneTrouble::Silent, "Your microphone gives only silence. It may be switched off, or the wrong one: pick another under Devices."),
    ] {
        let call = CallVm { microphone_trouble: Some(trouble), ..phone_bar::busy() };
        let bar = phone_bar::bar(&call, None, Recording::Off);
        let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), UPRIGHT, bar);
        assert!(ui.find(words).is_ok(), "nothing says {words:?}");
    }
}

#[test]
fn the_sheet_lists_what_the_row_has_no_room_for() {
    let sharing = phone_bar::busy();
    let idle = CallVm { status: CallStatus::Connected, ..CallVm::default() };
    for (call, names) in [
        (&sharing, &["Pause share", "Share audio", "Share options"][..]),
        (&idle, &["Share screen", "Share options"][..]),
    ] {
        let parts = phone_bar::parts(
            phone_bar::bar(call, Some(BarMenu::More), Recording::Off),
            UPRIGHT.width,
        );
        let shown: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
        let always = [
            "Raise hand",
            "React",
            "Soundboard",
            "Microphone options",
            "Camera options",
            "Devices",
        ];
        for name in names.iter().chain(&always) {
            assert!(shown.contains(name), "no {name:?}: {shown:?}");
        }
    }
}

#[test]
fn back_closes_the_sheet_and_stays_in_the_room() {
    let (mut shell, _port) = in_a_call();
    click(&mut shell, MORE);
    assert!(has_button(&shell, "Raise hand"), "the sheet did not open");
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(!has_button(&shell, "Raise hand"), "the sheet stayed open");
    assert!(has_button(&shell, "Leave"), "back left the call");
    assert!(!shell.gui().panels().drawer_open(), "one press closed two things");
}

#[test]
fn a_menu_opens_in_place_of_the_sheet_and_a_choice_closes_it() {
    let (mut shell, _port) = in_a_call();
    click(&mut shell, MORE);
    click(&mut shell, "React");
    assert!(!has_button(&shell, "Raise hand"), "the sheet is still there");
    assert_eq!(shell.gui().call_area().bar_menu(), Some(BarMenu::Reactions));

    click(&mut shell, MORE);
    assert_eq!(shell.gui().call_area().bar_menu(), None, "the key closes what is open");

    click(&mut shell, MORE);
    click(&mut shell, "Raise hand");
    assert_eq!(shell.gui().call_area().bar_menu(), None, "the sheet stayed over the call");
}

#[test]
fn the_picker_for_devices_opens_without_the_sheet_over_it() {
    let (mut shell, _port) = in_a_call();
    click(&mut shell, MORE);
    click(&mut shell, "Devices");
    assert!(shell.gui().device_picker_area().is_open(), "the picker did not open");
    assert_eq!(shell.gui().call_area().bar_menu(), None);
}

#[test]
fn a_wide_window_keeps_its_own_bar() {
    let (mut shell, _port) = in_a_call();
    send(&mut shell, Message::Panels(PanelMsg::Resized(Size::new(1280.0, 800.0))));
    assert!(!has_button(&shell, MORE));
    assert!(has_button(&shell, "Raise hand"));
    assert!(says(&shell, "General"));
}
