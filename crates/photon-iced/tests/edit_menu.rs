//! A held finger in a field opens a menu that cuts, copies, pastes and selects.

#![allow(clippy::expect_used)]

use iced::advanced::clipboard::Content;
use iced::mouse::{Button, Event as Mouse};
use iced::touch::{Event as Touch, Finger};
use iced::widget::{column, space};
use iced::{Event, Point, Widget as _};
use iced_test::{Simulator, simulator};
use photon_iced::field::{Field, text_input};
use photon_iced::long_press::HOLD;

const FINGER: Finger = Finger(1);

fn ui(field: Field<'_, String>) -> Simulator<'_, String> {
    simulator(
        column![
            space().height(200),
            field.id("field").on_input(|typed| typed)
        ]
        .boxed(),
    )
}

/// What `long_press` makes of a finger held at `at`.
fn hold(ui: &mut Simulator<'_, String>, at: Point) {
    ui.point_at(at);
    let _ = ui.simulate([Event::Touch(Touch::FingerPressed {
        id: FINGER,
        position: at,
    })]);
    // Presses in quick succession would count as more clicks than there are.
    std::thread::sleep(HOLD);
    let _ = ui.simulate([
        Event::Touch(Touch::FingerLost {
            id: FINGER,
            position: at,
        }),
        Event::Mouse(Mouse::ButtonPressed(Button::Right)),
        Event::Mouse(Mouse::ButtonReleased(Button::Right)),
    ]);
}

fn tap(ui: &mut Simulator<'_, String>, label: &str) {
    let at = ui.find(label).expect(label).bounds().center();
    ui.point_at(at);
    let _ = ui.simulate([
        Event::Touch(Touch::FingerPressed {
            id: FINGER,
            position: at,
        }),
        Event::Touch(Touch::FingerLifted {
            id: FINGER,
            position: at,
        }),
    ]);
}

/// On the first word.
const WORD: Point = Point::new(20.0, 212.0);

#[test]
fn a_held_finger_offers_to_cut_copy_paste_and_select() {
    let mut ui = ui(text_input("Name", "hello there"));
    assert!(ui.find("Paste").is_err());
    hold(&mut ui, WORD);
    for choice in ["Cut", "Copy", "Paste", "Select all"] {
        assert!(ui.find(choice).is_ok(), "no {choice}");
    }
}

#[test]
fn cutting_takes_the_word_that_was_held() {
    let mut ui = ui(text_input("Name", "hello there"));
    hold(&mut ui, WORD);
    tap(&mut ui, "Cut");
    assert!(ui.find("Cut").is_err(), "the menu stays open");
    assert_eq!(ui.into_messages().collect::<Vec<_>>(), [" there"]);
}

#[test]
fn everything_can_be_selected_and_then_cut() {
    let mut ui = ui(text_input("Name", "hello there"));
    hold(&mut ui, WORD);
    tap(&mut ui, "Select all");
    tap(&mut ui, "Cut");
    assert_eq!(ui.into_messages().collect::<Vec<_>>(), [""]);
}

#[test]
fn what_is_pasted_reaches_the_field() {
    let mut ui = ui(text_input("Name", ""));
    hold(&mut ui, WORD);
    tap(&mut ui, "Paste");
    let _ = ui.simulate([Event::Clipboard(iced::advanced::clipboard::Event::Read(
        Ok(Content::Text("pasted".to_owned()).into()),
    ))]);
    assert_eq!(ui.into_messages().collect::<Vec<_>>(), ["pasted"]);
}

#[test]
fn an_empty_field_offers_only_to_paste() {
    let mut ui = ui(text_input("Name", ""));
    hold(&mut ui, WORD);
    assert!(ui.find("Paste").is_ok());
    for choice in ["Cut", "Copy", "Select all"] {
        assert!(ui.find(choice).is_err(), "{choice} is offered");
    }
}

#[test]
fn a_password_is_never_offered_to_be_copied() {
    let mut ui = ui(text_input("Password", "secret").secure(true));
    hold(&mut ui, WORD);
    assert!(ui.find("Paste").is_ok());
    for choice in ["Cut", "Copy"] {
        assert!(ui.find(choice).is_err(), "{choice} is offered");
    }
}

#[test]
fn a_press_elsewhere_closes_it() {
    let mut ui = ui(text_input("Name", "hello"));
    hold(&mut ui, WORD);
    let elsewhere = Point::new(500.0, 600.0);
    ui.point_at(elsewhere);
    let _ = ui.simulate([Event::Touch(Touch::FingerPressed {
        id: FINGER,
        position: elsewhere,
    })]);
    assert!(ui.find("Paste").is_err());
}

#[test]
fn the_right_mouse_button_opens_nothing() {
    let mut ui = ui(text_input("Name", "hello"));
    ui.point_at(WORD);
    let _ = ui.simulate([Event::Mouse(Mouse::ButtonPressed(Button::Right))]);
    assert!(ui.find("Paste").is_err());
}
