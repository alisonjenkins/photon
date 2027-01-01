//! A call in a phone's narrow window takes all of it, with the chat one tap away.

mod support;

use iced::{Size, window};
use photon_client::CallMember;
use photon_core::FakeCore;
use photon_iced::panels::{PanelMsg, Rooms};
use photon_iced::phone::{Bars, Phone};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, settle_shows, shell, shows};

/// A signed-in shell of `size`, in the call of "General".
fn in_a_call(size: Size) -> Shell<FakeCore> {
    let mut general = room("!general:example.org", "General");
    general.call = vec![CallMember {
        user_id: "@bob:example.org".to_owned(),
        display_name: Some("Bob".to_owned()),
        avatar: None,
    }];
    let rooms = client()
        .with_room(general, Vec::new())
        .with_room(room("!other:example.org", "Other"), Vec::new());
    let mut shell = shell(rooms).with_phone(Phone::new(Bars::default, || {}));
    send(&mut shell, Message::Panels(PanelMsg::Resized(size)));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Join call");
    click(&mut shell, "Join call");
    settle_shows(&mut shell, "Leave");
    shell
}

#[test]
fn a_call_hides_the_chat_until_asked_for() {
    let mut shell = in_a_call(Size::new(400.0, 850.0));
    assert!(!shell.gui().composer_on_screen());

    click(&mut shell, "Show chat");
    assert!(shell.gui().composer_on_screen());
    assert!(shows(&shell, "Leave"), "the chat took the call's controls");

    click(&mut shell, "Hide chat");
    assert!(!shell.gui().composer_on_screen());
}

#[test]
fn a_room_picked_during_a_call_shows_its_chat() {
    let mut shell = in_a_call(Size::new(400.0, 850.0));
    click(&mut shell, "Open rooms");
    click(&mut shell, "Other");
    send(&mut shell, Message::CoreChanged);
    assert!(shell.gui().composer_on_screen());
    assert!(shows(&shell, "Leave"), "the call's controls went away");
}

#[test]
fn back_goes_from_the_chat_to_the_call_to_the_list() {
    let mut shell = in_a_call(Size::new(400.0, 850.0));
    click(&mut shell, "Show chat");
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(!shell.gui().composer_on_screen(), "the chat stayed open");
    assert_eq!(shell.gui().panels().place(true).rooms, Rooms::Away);

    send(&mut shell, Message::Escape(window::Id::unique()));
    assert_eq!(shell.gui().panels().place(true).rooms, Rooms::Drawer);
}

#[test]
fn a_wide_window_keeps_the_chat_beside_the_call() {
    let mut shell = in_a_call(Size::new(1280.0, 800.0));
    assert!(shell.gui().composer_on_screen());
}
