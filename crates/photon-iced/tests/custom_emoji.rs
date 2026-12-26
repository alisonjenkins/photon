//! Custom emoji in messages: fetched once their message is in view, drawn in the line, and their
//! names where the picture is not to be shown.
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;
use std::sync::Arc;

use iced::advanced::widget::Operation as _;
use iced::advanced::widget::operation;
use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced_test::simulator;
use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::DraftsApi as _;
use photon_client::ItemBody;
use photon_client::MentionTarget;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_core::client_port::FakePort;
use photon_iced::composer::ComposerMsg;
use photon_iced::emoji_picker::EmojiPickerMsg;
use photon_iced::emoji_picker::NO_PACKS;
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

#[test]
fn one_of_a_pack_is_offered_with_its_picture_and_sent_when_picked() {
    let pack = format!(
        r#"{{"images":{{"party_cat":{{"url":"{CAT}"}}}},"pack":{{"display_name":"Pets"}}}}"#
    );
    let mut secret = room(GENERAL, "General");
    secret.encrypted = true;
    let client = client();
    client.set_media(CAT, png(32));
    let client = client
        .with_room(secret, Vec::new())
        .with_image_pack(GENERAL, "", &pack);
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    for c in ":party".chars() {
        let typed = Action::Edit(Edit::Insert(c));
        send(&mut shell, Message::Composer(ComposerMsg::Edit(typed)));
    }
    assert!(support::shows(&shell, ":party_cat:"));
    assert!(support::shows(&shell, "Pets"));
    let note = "The pictures of custom emoji are not encrypted.";
    assert!(support::shows(&shell, note));
    assert_eq!(asked(&port), 1);
    click(&mut shell, ":party_cat:");
    let draft = DraftId::Composer(RoomId::new(GENERAL));
    assert_eq!(&*shell.core().draft(&draft).text, ":party_cat: ");
    send(&mut shell, Message::Composer(ComposerMsg::Send));
    let sent = port.sent_messages();
    let message = sent.first().expect("it was sent");
    assert_eq!(message.body, ":party_cat:");
    let target = message.mentions.first().map(|mention| &mention.target);
    assert!(
        matches!(target, Some(MentionTarget::Emoji(emoji)) if emoji.address == CAT),
        "{target:?}"
    );
}

/// General open in a shell, with one pack of a picture that is an emoji and a sticker. The
/// picture does not come, so its name stands in its place.
fn with_pack() -> (Shell<FakeCore>, FakePort) {
    let pack = format!(
        r#"{{"images":{{"party_cat":{{"url":"{CAT}","body":"a cat"}}}},"pack":{{"display_name":"Pets"}}}}"#
    );
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_image_pack(GENERAL, "", &pack);
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    (shell, port)
}

fn text(shell: &Shell<FakeCore>) -> String {
    let draft = DraftId::Composer(RoomId::new(GENERAL));
    shell.core().draft(&draft).text.to_string()
}

#[test]
fn the_card_beside_the_field_puts_emoji_where_the_caret_is() {
    let (mut shell, port) = with_pack();
    click(&mut shell, "Emoji");
    assert_eq!(asked(&port), 0, "no picture is on show yet");
    send(&mut shell, Message::EmojiPicker(EmojiPickerMsg::Query("rocket".to_owned())));
    send(&mut shell, Message::EmojiPicker(EmojiPickerMsg::Submit));
    assert_eq!(text(&shell), "\u{1f680}");

    click(&mut shell, "Emoji");
    click(&mut shell, "Custom");
    draw(&mut shell);
    assert!(support::shows(&shell, "Pets"));
    assert_eq!(asked(&port), 1);
    click(&mut shell, "party_cat");
    assert_eq!(text(&shell), "\u{1f680}:party_cat: ");
    assert!(!support::shows(&shell, "Pets"), "the card closed");
}

#[test]
fn a_sticker_of_the_card_is_sent_by_a_press() {
    let (mut shell, port) = with_pack();
    click(&mut shell, "Emoji");
    click(&mut shell, "Stickers");
    // Enter sends none.
    send(&mut shell, Message::EmojiPicker(EmojiPickerMsg::Submit));
    assert!(!port.requests().contains(&"send_sticker"));
    draw(&mut shell);
    click(&mut shell, "party_cat");
    let sent = port.requests();
    let sent = sent.iter().filter(|name| **name == "send_sticker");
    assert_eq!(sent.count(), 1);
    assert_eq!(text(&shell), "");
}

#[test]
fn a_pack_of_the_card_is_used_everywhere_and_hidden() {
    let (mut shell, port) = with_pack();
    click(&mut shell, "Emoji");
    click(&mut shell, "Custom");
    click(&mut shell, "Use everywhere");
    assert!(port.requests().contains(&"use_pack"));
    assert!(support::shows(&shell, "Stop using everywhere"));
    click(&mut shell, "Hide");
    assert!(!support::shows(&shell, "Pets"));
    assert!(support::shows(&shell, NO_PACKS));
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
    open_menu(&mut shell);
    click(&mut shell, "Always hide cat");
    send(&mut shell, Message::CoreChanged);
    assert!(support::shows(&shell, "so a cat there"));
    open_menu(&mut shell);
    assert!(!support::shows(&shell, "Always hide cat"));
}
