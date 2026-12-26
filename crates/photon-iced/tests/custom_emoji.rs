//! Custom emoji in messages: fetched once their message is in view, drawn in the line, and their
//! names where the picture is not to be shown.
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;
use std::sync::Arc;

use iced::advanced::widget::Operation as _;
use iced::advanced::widget::operation;
use iced_test::simulator;
use photon_client::ItemBody;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_core::client_port::FakePort;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::draw;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell_with_port;

const GENERAL: &str = "!general:example.org";
const CAT: &str = "mxc://example.org/cat";

fn png(side: u32) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(side, side)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("encode test png");
    bytes.into_inner()
}

fn emoji(address: &str) -> String {
    format!("<img data-mx-emoticon src=\"{address}\" alt=\"a cat\" title=\"cat\" height=\"32\">")
}

/// A shell with General open, where Bob wrote `html`, once what that asks for has come.
fn opened(client: &FakeClient, html: &str) -> (Shell<FakeCore>, FakePort) {
    let mut item = message_from_bob("m1", "plain");
    if let ItemBody::Event(event) = &mut item.body {
        event.formatted = Some(html.to_owned());
    }
    let client = client
        .clone()
        .with_room(room(GENERAL, "General"), vec![item]);
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    draw(&mut shell);
    let asked_at_once = asked(&port);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(asked(&port), asked_at_once, "a picture waited for something else to happen");
    (shell, port)
}

fn asked(port: &FakePort) -> usize {
    let requests = port.requests();
    requests
        .iter()
        .filter(|name| **name == "fetch_media")
        .count()
}

fn open_menu(shell: &mut Shell<FakeCore>) {
    let row = Arc::from("m1");
    send(shell, Message::Timeline(TimelineMsg::ToggleMenu(row)));
}

/// What Ctrl+A and Ctrl+C take from the window.
fn copied(shell: &Shell<FakeCore>) -> String {
    let mut ui = simulator(shell.view());
    let mut all = operation::text::select_all();
    ui.operate(&mut operation::black_box(&mut all));
    let mut copy = operation::text::copy();
    ui.operate(&mut operation::black_box(&mut copy));
    match copy.finish() {
        operation::Outcome::Some(text) => text,
        _ => String::new(),
    }
}

#[test]
fn an_emoji_is_fetched_once_and_copied_as_its_words() {
    let client = client();
    client.set_media(CAT, png(32));
    let cat = emoji(CAT);

    let (mut shell, port) = opened(&client, &format!("<p>so {cat} and {cat} there</p>"));
    assert_eq!(asked(&port), 1);
    draw(&mut shell);

    let text = copied(&shell);
    assert!(text.contains("so a cat and a cat there"), "{text:?}");
    assert_eq!(asked(&port), 1);
}

#[test]
fn an_emoji_that_does_not_come_shows_its_words() {
    let (shell, port) = opened(&client(), &format!("<p>so {} there</p>", emoji(CAT)));
    assert_eq!(asked(&port), 1);
    assert!(support::shows(&shell, "so a cat there"));
}

#[test]
fn an_emoji_too_large_shows_its_words() {
    let client = client();
    client.set_media(CAT, png(1025));
    let (shell, _) = opened(&client, &format!("<p>so {} there</p>", emoji(CAT)));
    assert!(support::shows(&shell, "so a cat there"));
}

#[test]
fn another_address_is_never_asked_for() {
    let html = format!("<p><b>so</b> {}</p>", emoji("https://example.org/cat.png"));
    let (shell, port) = opened(&client(), &html);
    assert_eq!(asked(&port), 0);
    assert!(support::shows(&shell, "so a cat"));
}

#[test]
fn an_emoji_in_a_closed_spoiler_is_not_asked_for_yet() {
    let html = format!("<span data-mx-spoiler>{}</span>", emoji(CAT));
    let (_, port) = opened(&client(), &html);
    assert_eq!(asked(&port), 0);
}

#[test]
fn one_is_hidden_everywhere_from_the_menu_of_its_message() {
    let client = client();
    client.set_media(CAT, png(32));
    let html = format!("<p>so {} there</p>", emoji(CAT));
    let (mut shell, _) = opened(&client, &html);
    assert!(!support::shows(&shell, "so a cat there"));

    open_menu(&mut shell);
    click(&mut shell, "Always hide cat");
    send(&mut shell, Message::CoreChanged);
    assert!(support::shows(&shell, "so a cat there"));
    open_menu(&mut shell);
    assert!(!support::shows(&shell, "Always hide cat"));
}
