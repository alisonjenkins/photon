//! Reactions: the chips under a message and the quick reactions in its action bar.
#![allow(clippy::expect_used)]

mod support;

use iced::Event;
use iced::mouse;
use iced_test::simulator;
use photon_client::ItemBody;
use photon_client::Reaction;
use photon_client::Reactor;
use photon_iced::shell::Message;
use photon_iced::timeline::{ACTIONS_LABEL, TimelineMsg};
use support::keyboard::{Key, Keyboard};
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

fn opened_on_bobs_message() -> photon_iced::shell::Shell<photon_core::FakeCore> {
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello there")],
    );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn a_quick_reaction_adds_a_chip_and_the_chip_takes_it_back() {
    let mut shell = opened_on_bobs_message();

    click(&mut shell, ACTIONS_LABEL);
    click(&mut shell, "👍");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "👍 1"), "the reaction did not become a chip");

    click(&mut shell, "👍 1");
    send(&mut shell, Message::CoreChanged);
    assert!(
        !shows(&shell, "👍 1"),
        "pressing the chip did not take it back"
    );
}

#[test]
fn tab_reaches_the_action_bar_and_enter_opens_it() {
    let mut shell = opened_on_bobs_message();
    let mut keys = Keyboard::new();

    let mut toggled = false;
    for _ in 0..24 {
        let _ = keys.press(shell.view(), Key::Tab);
        let pressed = keys.press(shell.view(), Key::Enter);
        if pressed
            .iter()
            .any(|m| matches!(m, Message::Timeline(TimelineMsg::ToggleActions(_))))
        {
            toggled = true;
            for message in pressed {
                send(&mut shell, message);
            }
            break;
        }
    }
    assert!(toggled, "Tab never reached the message's action bar button");

    // Focus stays on the "⋯" as the bar opens before it, so Shift+Tab steps back into it.
    for _ in 0..2 {
        let _ = keys.press(shell.view(), Key::ShiftTab);
    }
    let reacted = keys.press(shell.view(), Key::Space);
    assert!(
        reacted
            .iter()
            .any(|m| matches!(m, Message::Timeline(TimelineMsg::PickEmoji(_)))),
        "two stops back from the bar's \"⋯\" is not its +: {reacted:?}"
    );
}

#[test]
fn resting_the_pointer_on_a_reaction_says_who_reacted() {
    const WHO: &str = "Bob and Carol reacted with :+1:";
    let named = |name: &str| Reactor {
        user_id: format!("@{name}:example.org"),
        display_name: Some(name.to_owned()),
    };
    let mut liked = message_from_bob("m1", "hello there");
    if let ItemBody::Event(event) = &mut liked.body {
        event.reactions = vec![Reaction {
            key: "👍".to_owned(),
            count: 2,
            mine: false,
            others: vec![named("Bob"), named("Carol")],
        }];
    }
    let mut shell = shell(client().with_room(room(GENERAL, "General"), vec![liked]));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, WHO), "it shows before the pointer is there");

    let mut ui = simulator(shell.view());
    let position = ui.find("👍 2").expect("a chip").bounds().center();
    ui.point_at(position);
    let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
    assert!(ui.find(WHO).is_ok(), "nothing says who reacted");
}
