//! The room switcher and the room keys (spec 017, T032, rows 15 and 16): Ctrl+K opens a card
//! of every room, Up/Down/Home/End move its highlight, Enter or a row opens a room, Escape
//! closes it; Alt+Up/Down step to the room above or below without opening anything.
#![allow(clippy::expect_used)]

mod support;

use iced::keyboard::Modifiers;
use photon_api::RoomId;
use photon_api::calls::{CallStatus, CallVm};
use photon_api::frontend::CallView;
use photon_api::keymap::{Action, KeymapApi};
use photon_api::navigation::RoomStep;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::panels::PanelMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::shortcuts::Pressed;
use photon_iced::switcher::{Move, SwitcherMsg};
use support::keyboard::{Key as Press, Keyboard};
use support::{client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

fn signed_in() -> Shell<FakeCore> {
    let mut shell = shell(
        client()
            .with_room(room(GENERAL, "General"), Vec::new())
            .with_room(room(RANDOM, "Random"), Vec::new()),
    );
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn open(shell: &mut Shell<FakeCore>) -> Option<RoomId> {
    shell.gui().open_room_id().cloned()
}

/// The press the core's keymap binds to `action`.
fn chord_of(shell: &Shell<FakeCore>, action: Action) -> Message {
    let keymap = shell.core().keymap().snapshot();
    let chord = keymap
        .bindings
        .iter()
        .find(|binding| binding.action == action)
        .map(|binding| binding.chord)
        .expect("the action is bound");
    let mut modifiers = Modifiers::empty();
    if chord.primary {
        modifiers |= if keymap.style == photon_api::keymap::ModifierStyle::Pc {
            Modifiers::CTRL
        } else {
            Modifiers::LOGO
        };
    }
    if chord.shift {
        modifiers |= Modifiers::SHIFT;
    }
    if chord.alt {
        modifiers |= Modifiers::ALT;
    }
    Message::Pressed(Pressed {
        key: chord.key,
        modifiers,
    })
}

#[test]
fn the_switcher_shortcut_opens_the_card_and_escape_closes_it() {
    let mut shell = signed_in();
    assert!(!shows(&shell, "Switch room"));

    let press = chord_of(&shell, Action::QuickSwitcher);
    send(&mut shell, press);

    assert!(shows(&shell, "Switch room"), "the card is open");
    assert!(shows(&shell, "General") && shows(&shell, "Random"));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Switch room"), "Escape closes it");
}

#[test]
fn enter_opens_the_highlighted_room_and_closes_the_card() {
    let mut shell = signed_in();
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    send(&mut shell, Message::Switcher(SwitcherMsg::Move(Move::Last)));
    let last = shell.gui().switcher_area().highlighted().cloned();
    assert!(last.is_some(), "a row is highlighted");

    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));

    assert_eq!(open(&mut shell), last, "Enter opens the highlighted room");
    assert!(!shows(&shell, "Switch room"), "and closes the card");
}

#[test]
fn a_row_is_reached_with_tab_and_opens_its_room() {
    let mut shell = signed_in();
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    let mut keys = Keyboard::new();

    let _ = keys.press(shell.view(), Press::Tab);
    let sent = keys.press(shell.view(), Press::Enter);

    assert_eq!(sent.len(), 1, "Enter on a focused row sends one message");
    let picked = match sent.first() {
        Some(Message::Switcher(SwitcherMsg::Pick(room))) => Some(room.clone()),
        _ => None,
    };
    assert!(picked.is_some(), "a row picks its room, sent {sent:?}");
    for message in sent {
        send(&mut shell, message);
    }
    assert_eq!(open(&mut shell), picked);
    assert!(!shows(&shell, "Switch room"));
}

#[test]
fn moves_and_enter_do_nothing_while_the_card_is_closed() {
    let mut shell = signed_in();
    let before = open(&mut shell);
    send(&mut shell, Message::Switcher(SwitcherMsg::Move(Move::Down)));
    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));
    assert_eq!(open(&mut shell), before);
    assert!(!shows(&shell, "Switch room"));
}

#[test]
fn the_room_keys_step_between_rooms() {
    let mut shell = signed_in();
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);

    let next = chord_of(&shell, Action::NextRoom);
    send(&mut shell, next);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(
        open(&mut shell),
        Some(RoomId::new(RANDOM)),
        "Next moves down"
    );

    let previous = chord_of(&shell, Action::PreviousRoom);
    send(&mut shell, previous);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(
        open(&mut shell),
        Some(RoomId::new(GENERAL)),
        "Previous moves back up"
    );
}

#[test]
fn a_step_with_nowhere_to_go_leaves_the_room_open() {
    let mut shell = signed_in();
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::StepRoom(RoomStep::NextUnread));
    assert_eq!(
        open(&mut shell),
        Some(RoomId::new(GENERAL)),
        "no room has anything unread"
    );
}

#[test]
fn a_room_from_the_switcher_closes_the_rooms_drawer_as_a_click_does() {
    let mut shell = signed_in();
    send(
        &mut shell,
        Message::Panels(PanelMsg::Resized(iced::Size::new(600.0, 900.0))),
    );
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    shell.gui().call_area().show_call(&CallVm {
        status: CallStatus::Connected,
        ..CallVm::default()
    });
    support::click(&mut shell, "Open rooms");
    assert!(shows(&shell, "Close rooms"), "the drawer is open");

    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));

    assert!(shows(&shell, "Open rooms"), "the pick closed the drawer");
}
