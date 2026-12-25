//! The room switcher and the room keys (spec 017, T032, rows 15 and 16): Ctrl+K opens a card
//! that finds a room or a direct chat by name, Up/Down move its highlight, Enter or a row opens
//! a room, Escape closes it; Alt+Up/Down step to the room above or below without opening anything.
#![allow(clippy::expect_used)]

mod support;

use iced::keyboard::Modifiers;
use photon_api::RoomId;
use photon_api::calls::{CallStatus, CallVm};
use photon_api::frontend::CallView;
use photon_api::join::JoinApi;
use photon_api::keymap::{Action, KeymapApi};
use photon_api::navigation::NavigationApi as _;
use photon_api::navigation::RailEntry;
use photon_api::navigation::RoomStep;
use photon_api::navigation::Visit;
use photon_api::rooms::RoomsApi as _;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::panels::PanelMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::shortcuts::Pressed;
use photon_iced::switcher::{Move, SwitcherMsg, Target};
use support::keyboard::{Key as Press, Keyboard};
use support::{client, room, send, shell, shows};

/// The card's title.
const CARD: &str = "Go to a room or person";
/// Said when nothing typed matches a room or a person.
const NOBODY: &str = "Nobody found. You can enter a whole user id, like @name:example.org.";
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
    assert!(!shows(&shell, CARD));

    let press = chord_of(&shell, Action::QuickSwitcher);
    send(&mut shell, press);

    assert!(shows(&shell, CARD), "the card is open");
    assert!(shows(&shell, "General") && shows(&shell, "Random"));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, CARD), "Escape closes it");
}

#[test]
fn enter_opens_the_highlighted_room_and_closes_the_card() {
    let mut shell = signed_in();
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    send(&mut shell, Message::Switcher(SwitcherMsg::Move(Move::Last)));
    let last = match shell.gui().switcher_area().highlighted() {
        Some(Target::Room(room)) => Some(room),
        _ => None,
    };
    assert!(last.is_some(), "a room is highlighted");

    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));

    assert_eq!(open(&mut shell), last, "Enter opens the highlighted room");
    assert!(!shows(&shell, CARD), "and closes the card");
}

#[test]
fn enter_with_nothing_typed_goes_between_the_two_rooms_used_last() {
    let mut shell = signed_in();
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::OpenRoom(RoomId::new(RANDOM)));
    for wanted in [GENERAL, RANDOM] {
        send(&mut shell, Message::Switcher(SwitcherMsg::Open));
        send(&mut shell, Message::Switcher(SwitcherMsg::Enter));
        assert_eq!(open(&mut shell), Some(RoomId::new(wanted)));
    }
}

#[test]
fn a_row_is_reached_with_tab_and_opens_its_room() {
    let mut shell = signed_in();
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    let mut keys = Keyboard::new();

    // The search field comes first.
    let _ = keys.press(shell.view(), Press::Tab);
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
    assert!(!shows(&shell, CARD));
}

#[test]
fn typing_a_name_finds_the_room_and_enter_opens_it() {
    let mut shell = signed_in();
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));

    // Typed in the field itself, one key at a time.
    for typed in ["r", "ra"] {
        let sent: Vec<Message> = {
            let mut ui = iced_test::simulator(shell.view());
            let field = iced_test::core::widget::Id::new(photon_iced::switcher::SEARCH_ID);
            assert!(ui.click(field).is_ok(), "the card has a search field");
            let _ = ui.typewrite(typed.get(typed.len() - 1..).unwrap_or_default());
            ui.into_messages().collect()
        };
        assert!(
            sent.iter()
                .any(|sent| matches!(sent, Message::Switcher(SwitcherMsg::Query(_)))),
            "typing searches, sent {sent:?}"
        );
        send(
            &mut shell,
            Message::Switcher(SwitcherMsg::Query(typed.to_owned())),
        );
    }
    assert_eq!(
        shell.gui().switcher_area().highlighted(),
        Some(Target::Room(RoomId::new(RANDOM)))
    );
    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));

    assert_eq!(open(&mut shell), Some(RoomId::new(RANDOM)));
    assert!(!shows(&shell, CARD));
}

/// Signed in, with Robin and Rob in the homeserver's directory and no chat with either.
fn with_people(client: photon_client::fake::FakeClient) -> Shell<FakeCore> {
    let person = |id: &str, name: &str| photon_client::FoundUser {
        user_id: id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
    };
    let mut shell = shell(
        client
            .with_room(room(GENERAL, "General"), Vec::new())
            .with_directory(vec![
                person("@robin:example.org", "Robin"),
                person("@rob:example.org", "Rob"),
            ]),
    );
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    shell
}

fn typed(shell: &mut Shell<FakeCore>, text: &str) {
    send(
        shell,
        Message::Switcher(SwitcherMsg::Query(text.to_owned())),
    );
}

#[test]
fn a_person_with_no_chat_yet_is_found_and_enter_starts_one() {
    let mut shell = with_people(client());
    typed(&mut shell, "rob");
    assert!(shows(&shell, "Robin") && shows(&shell, "Rob"));
    let before = open(&mut shell);
    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));
    assert!(shows(&shell, CARD), "Enter guessed whom to write to");
    assert_eq!(open(&mut shell), before);

    typed(&mut shell, "robin");
    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));

    assert!(!shows(&shell, CARD), "the card stays over the new chat");
    let opened = open(&mut shell);
    assert!(opened.is_some() && opened != before, "no chat opened");
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    assert!(!shows(&shell, "Rob"), "the last search is still shown");
}

#[test]
fn a_chat_that_could_not_start_says_why_on_the_card() {
    let client = client();
    client.fail_next(photon_client::fake::Operation::StartDm, "no");
    let mut shell = with_people(client);
    typed(&mut shell, "robin");
    support::click(&mut shell, "Robin");
    let refused = "Starting the direct message failed. The log has details.";
    assert!(shows(&shell, CARD) && shows(&shell, refused));

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    assert!(!shows(&shell, refused), "the last failure is still shown");
}

#[test]
fn a_wake_while_typing_keeps_the_search() {
    let mut shell = signed_in();
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    send(
        &mut shell,
        Message::Switcher(SwitcherMsg::Query("zzz".to_owned())),
    );
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, NOBODY));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    assert!(!shows(&shell, NOBODY), "it opens on every room again");
}

#[test]
fn moves_and_enter_do_nothing_while_the_card_is_closed() {
    let mut shell = signed_in();
    let before = open(&mut shell);
    send(&mut shell, Message::Switcher(SwitcherMsg::Move(Move::Down)));
    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));
    assert_eq!(open(&mut shell), before);
    assert!(!shows(&shell, CARD));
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
fn back_and_forward_return_to_the_rooms_opened_before() {
    let mut shell = signed_in();
    for room in [GENERAL, RANDOM] {
        send(&mut shell, Message::OpenRoom(RoomId::new(room)));
        send(&mut shell, Message::CoreChanged);
    }
    let back = chord_of(&shell, Action::RoomBack);
    send(&mut shell, back);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(open(&mut shell), Some(RoomId::new(GENERAL)), "back");

    let forward = chord_of(&shell, Action::RoomForward);
    send(&mut shell, forward);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(open(&mut shell), Some(RoomId::new(RANDOM)), "forward");

    let window = iced::window::Id::unique();
    send(&mut shell, Message::VisitButton(Visit::Back, window));
    send(&mut shell, Message::CoreChanged);
    assert_eq!(open(&mut shell), Some(RoomId::new(GENERAL)), "the mouse");

    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    send(&mut shell, Message::VisitButton(Visit::Forward, window));
    send(&mut shell, Message::CoreChanged);
    assert_eq!(
        shell.core().rooms().snapshot().open,
        photon_api::rooms::RoomOpenState::Open {
            room: RoomId::new(GENERAL)
        },
        "a card is open"
    );
}

#[test]
fn the_space_shortcuts_move_along_the_rail() {
    let mut shell = signed_in();
    let shown = |shell: &Shell<FakeCore>| shell.core().navigation().snapshot().shown.clone();
    assert_eq!(shown(&shell), RailEntry::Home);
    let previous = chord_of(&shell, Action::PreviousSpace);
    send(&mut shell, previous);
    assert_eq!(shown(&shell), RailEntry::People);
    let next = chord_of(&shell, Action::NextSpace);
    send(&mut shell, next);
    assert_eq!(shown(&shell), RailEntry::Home);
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

#[test]
fn a_rooms_address_is_looked_up_on_the_join_card() {
    let mut shell = signed_in();
    let before = open(&mut shell);
    send(&mut shell, Message::Switcher(SwitcherMsg::Open));
    typed(&mut shell, "#new:example.org");
    assert!(shows(&shell, "Look up a room"));

    send(&mut shell, Message::Switcher(SwitcherMsg::Enter));

    assert!(!shows(&shell, CARD), "the switcher gives way");
    assert!(
        shell.core().joining().snapshot().is_some(),
        "the join card is open on the address"
    );
    assert_eq!(open(&mut shell), before, "and nothing is joined yet");
}
