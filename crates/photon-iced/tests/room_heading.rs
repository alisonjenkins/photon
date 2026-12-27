//! The line over the chat names the open room, and in a wide window holds the buttons of the
//! side panel's pages too.
#![allow(clippy::expect_used)]

mod support;

use iced::Size;
use photon_core::FakeCore;
use photon_iced::panels::PanelMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

fn signed_in(width: f32) -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let size = Size::new(width, 800.0);
    send(&mut shell, Message::Panels(PanelMsg::Resized(size)));
    shell
}

/// Where `label` is drawn in a window `width` wide.
fn top_of(shell: &Shell<FakeCore>, width: f32, label: &str) -> f32 {
    let mut ui = iced_test::Simulator::with_size(
        iced::Settings::default(),
        Size::new(width, 800.0),
        shell.view(),
    );
    ui.find(label).expect("on show").bounds().y
}

#[test]
fn the_room_is_named_with_the_room_list_hidden() {
    let mut shell = signed_in(1280.0);
    click(&mut shell, "General");
    click(&mut shell, "Hide rooms");
    assert!(shows(&shell, "General"), "nothing says which room is open");
}

#[test]
fn only_a_wide_chat_has_the_openers_beside_the_name() {
    for (width, beside) in [(1600.0, true), (900.0, false)] {
        let mut shell = signed_in(width);
        click(&mut shell, "General");
        let apart = top_of(&shell, width, "Members") - top_of(&shell, width, "Hide rooms");
        assert_eq!(apart.abs() < 10.0, beside, "{width}: {apart}");
        click(&mut shell, "Members");
        assert!(shows(&shell, "Close members"), "{width}");
    }
}
