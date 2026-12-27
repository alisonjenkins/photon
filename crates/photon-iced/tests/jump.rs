//! Going to a message in the iced window: a press on a reply's quote or on a link to a message
//! brings that message on screen, however old, and there is a way back to the newest.

mod support;

use std::sync::Arc;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use photon_client::ItemBody;
use photon_client::ReplyQuote;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::jump::BACK_TO_REPLY;
use photon_iced::jump::LOAD_NEWER;
use photon_iced::jump::SHOW_LATEST;
use photon_iced::shell::MESSAGE_NOT_FOUND;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";
const QUOTE: &str = "A message that is not loaded";

/// An answer to `$m{to}`.
fn answer(to: &str) -> TimelineItem {
    let mut answer = message_from_bob("answer", "that one");
    if let ItemBody::Event(event) = &mut answer.body {
        event.in_reply_to = Some(ReplyQuote {
            event_id: format!("$m{to}"),
            quoted: None,
        });
    }
    answer
}

/// Twenty old messages in General, then an answer to `$m{to}`; Random is another room.
fn rooms(to: &str) -> FakeClient {
    client()
        .with_room(room(GENERAL, "General"), vec![answer(to)])
        .with_history(
            GENERAL,
            (0..20)
                .map(|at| message_from_bob(&format!("m{at}"), &format!("old {at}")))
                .collect(),
        )
        .with_room(room(RANDOM, "Random"), vec![message_from_bob("r1", "in random")])
}

/// A signed-in shell with `name` open.
fn opened(client: FakeClient, name: &str) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, name);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn open_link(href: &str) -> Message {
    Message::Timeline(TimelineMsg::OpenLink(Arc::from(href)))
}

#[test]
fn pressing_a_quote_shows_the_message_it_answers() {
    let mut shell = opened(rooms("4"), "General");
    assert!(!shows(&shell, "old 4"), "the message was loaded already");

    click(&mut shell, QUOTE);

    assert!(shows(&shell, "old 4"), "the message is not on screen");
    assert!(!shows(&shell, "that one"), "the newest messages still show");
}

#[test]
fn a_quote_whose_message_is_gone_says_so_and_leaves_the_room_as_it_was() {
    let mut shell = opened(rooms("99"), "General");

    click(&mut shell, QUOTE);

    assert!(shows(&shell, MESSAGE_NOT_FOUND), "the failure is not shown");
    assert!(shows(&shell, "that one"), "the newest messages went");
    assert!(!shows(&shell, SHOW_LATEST));
}

#[test]
fn the_pill_goes_back_to_the_newest_messages() {
    let mut shell = opened(rooms("4"), "General");
    assert!(!shows(&shell, SHOW_LATEST), "a way back with nowhere to go");
    click(&mut shell, QUOTE);

    click(&mut shell, SHOW_LATEST);

    assert!(shows(&shell, "that one"), "the newest messages do not show");
    assert!(!shows(&shell, SHOW_LATEST), "the pill stays");
}

#[test]
fn after_a_quote_there_is_a_way_back_to_the_reply() {
    let mut shell = opened(rooms("4"), "General");
    click(&mut shell, QUOTE);

    click(&mut shell, BACK_TO_REPLY);

    assert!(shows(&shell, "that one"), "the reply is not on screen");
    assert!(!shows(&shell, "old 4"));
    assert!(!shows(&shell, BACK_TO_REPLY), "there is nothing more to go back to");
}

#[test]
fn a_link_to_a_message_has_no_reply_to_go_back_to() {
    let mut shell = opened(rooms("4"), "General");
    send(&mut shell, open_link("https://matrix.to/#/!general:example.org/$m4"));
    assert!(shows(&shell, SHOW_LATEST));
    assert!(!shows(&shell, BACK_TO_REPLY));
}

#[test]
fn scrolled_up_among_loaded_messages_the_pill_leads_down_again() {
    let mut shell = opened(rooms("4"), "General");
    send(&mut shell, Message::Timeline(TimelineMsg::Scrolled { away: true }));
    assert!(shows(&shell, SHOW_LATEST), "no way back while scrolled up");

    click(&mut shell, SHOW_LATEST);

    assert!(shows(&shell, "that one"));
    assert!(!shows(&shell, SHOW_LATEST), "the pill stays");
}

#[test]
fn newer_messages_load_until_the_newest() {
    let mut shell = opened(rooms("16"), "General");
    click(&mut shell, QUOTE);
    assert!(!shows(&shell, "old 19"));

    click(&mut shell, LOAD_NEWER);

    assert!(shows(&shell, "that one"), "the newest message did not load");
    assert!(!shows(&shell, LOAD_NEWER), "more is offered at the end");
}

#[test]
fn a_link_to_a_message_in_another_room_opens_it_there() {
    let mut shell = opened(rooms("4"), "Random");

    send(
        &mut shell,
        open_link("https://matrix.to/#/!general:example.org/$m4"),
    );

    assert!(shows(&shell, "old 4"), "the linked message is not on screen");
    assert!(!shows(&shell, "in random"), "the other room still shows");
}

#[test]
fn sending_goes_back_to_the_newest_messages() {
    let mut shell = opened(rooms("4"), "General");
    click(&mut shell, QUOTE);

    for letter in "back again".chars() {
        let typed = Action::Edit(Edit::Insert(letter));
        send(&mut shell, Message::Composer(ComposerMsg::Edit(typed)));
    }
    send(&mut shell, Message::Composer(ComposerMsg::Send));

    assert!(shows(&shell, "back again"), "the sent message is not shown");
    assert!(!shows(&shell, SHOW_LATEST), "still in the past");
}

#[test]
fn a_room_left_among_old_messages_opens_there_again() {
    let mut shell = opened(rooms("4"), "General");
    click(&mut shell, QUOTE);
    assert!(shows(&shell, "old 4"));

    click(&mut shell, "Random");
    assert!(shows(&shell, "in random"));
    click(&mut shell, "General");

    assert!(shows(&shell, "old 4"), "it opened somewhere else");
    assert!(!shows(&shell, "that one"), "it opened at its newest messages");

    click(&mut shell, SHOW_LATEST);
    click(&mut shell, "Random");
    click(&mut shell, "General");
    assert!(shows(&shell, "that one"), "left at its newest messages, it opened elsewhere");
}
