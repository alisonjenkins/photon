//! Very long messages, folded until the person asks for the rest.
#![allow(clippy::expect_used)]

mod support;

use iced::Element;
use iced::Point;
use iced::Size;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::text;
use iced_test::Simulator;
use iced_test::simulator;
use photon_core::FakeCore;
use photon_iced::focusable_button::focusable_button;
use photon_iced::long_message::FOLDED;
use photon_iced::long_message::SHOW_ALL;
use photon_iced::long_message::SHOW_LESS;
use photon_iced::long_message::TALLEST;
use photon_iced::long_message::long_message;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Msg {
    Words,
    Toggle,
    Below,
}

/// Words `height` tall that say when they are pressed, and a button under the message.
fn view(height: f32, open: bool) -> Element<'static, Msg> {
    let words = focusable_button(text("words").height(height), Msg::Words)
        .padding(0)
        .width(200)
        .boxed();
    let toggle = focusable_button(text("toggle"), Msg::Toggle).boxed();
    let below = focusable_button(text("below").height(200), Msg::Below).width(200);
    column![long_message(words, toggle, open, 1.0), below].boxed()
}

/// What a press at `y` says.
fn press(height: f32, open: bool, y: f32) -> Vec<Msg> {
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        Size::new(400.0, 2_000.0),
        view(height, open),
    );
    ui.point_at(Point::new(20.0, y));
    let _ = ui.simulate(iced_test::simulator::click());
    ui.into_messages().collect()
}

#[test]
fn a_fold_hides_the_rest_from_the_pointer_and_shows_a_button() {
    let tall = TALLEST + 300.0;
    assert_eq!(press(tall, false, FOLDED - 5.0), [Msg::Words]);
    assert_eq!(press(tall, false, FOLDED + 15.0), [Msg::Toggle]);
    // The hidden words reach this far down, under what is drawn there.
    assert_eq!(press(tall, false, FOLDED + 100.0), [Msg::Below]);
}

#[test]
fn an_open_message_shows_all_its_words_with_the_button_below() {
    let tall = TALLEST + 300.0;
    assert_eq!(press(tall, true, tall - 5.0), [Msg::Words]);
    assert_eq!(press(tall, true, tall + 15.0), [Msg::Toggle]);
}

#[test]
fn words_that_fit_have_no_button() {
    assert_eq!(press(100.0, false, 95.0), [Msg::Words]);
    assert_eq!(press(100.0, false, 115.0), [Msg::Below]);
}

fn opened(body: &str) -> Shell<FakeCore> {
    let item = message_from_bob("m1", body);
    let client = client().with_room(room("!general:example.org", "General"), vec![item]);
    let mut shell = support::shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn show_all_opens_a_long_message_and_show_less_folds_it() {
    let mut shell = opened(&format!("{}the end", "one more line\n".repeat(60)));
    click(&mut shell, SHOW_ALL);
    assert!(!shows(&shell, SHOW_ALL), "the message is still folded");
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        // The timeline is at its foot, where the button is, once it has been drawn.
        ui.draw(&iced::Theme::Dark);
        assert!(ui.click(SHOW_LESS).is_ok(), "there is no way back");
        ui.into_messages().collect()
    };
    for message in messages {
        send(&mut shell, message);
    }
    assert!(shows(&shell, SHOW_ALL), "the message did not fold");
}

#[test]
fn a_message_of_a_few_lines_does_not_fold() {
    // Long enough to be asked, yet it fits.
    let shell = opened(&"line\n".repeat(15));
    assert!(!shows(&shell, SHOW_ALL));
}
