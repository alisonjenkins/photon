//! The emoji picker in the iced window: "+" in a message's action bar opens it, a search
//! narrows it through the core, and a pick reacts with that emoji and is kept as recent.

mod support;

use photon_iced::emoji_picker::react_with;
use photon_iced::emoji_picker::{EmojiPickerMsg, PICKER_TITLE};
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::{ACTIONS_LABEL, MORE_REACTIONS};
use photon_core::FakeCore;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

fn opened_on_bobs_message() -> Shell<FakeCore> {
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

fn open_picker(shell: &mut Shell<FakeCore>) {
    click(shell, ACTIONS_LABEL);
    click(shell, MORE_REACTIONS);
}

#[test]
fn a_searched_pick_reacts_with_it_and_is_recent_next_time() {
    let mut shell = opened_on_bobs_message();

    open_picker(&mut shell);
    assert!(shows(&shell, PICKER_TITLE), "the picker did not open");
    send(
        &mut shell,
        Message::EmojiPicker(EmojiPickerMsg::Query("tada".to_owned())),
    );
    click(&mut shell, "🎉");
    send(&mut shell, Message::CoreChanged);

    assert!(!shows(&shell, PICKER_TITLE), "the picker stayed open");
    assert!(shows(&shell, "🎉 1"), "the pick did not become a reaction");

    open_picker(&mut shell);
    assert!(shows(&shell, "Recently used"), "the pick is not recent");
}

#[test]
fn an_emoji_used_once_is_a_quick_reaction_from_then_on() {
    let mut shell = opened_on_bobs_message();
    open_picker(&mut shell);
    assert!(!shows(&shell, "🚀 1"));
    send(
        &mut shell,
        Message::EmojiPicker(EmojiPickerMsg::Query("rocket".to_owned())),
    );
    click(&mut shell, "🚀");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "🚀 1"), "the pick did not become a reaction");

    // The action bar offers it now, where the usual party popper was, and a press takes the
    // reaction back.
    if !shows(&shell, MORE_REACTIONS) {
        click(&mut shell, ACTIONS_LABEL);
    }
    assert!(!shows(&shell, "🎉"), "the least used one kept its place");
    click(&mut shell, "🚀");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "🚀 1"), "the bar's rocket did not react");
}

#[test]
fn escape_closes_the_picker_without_reacting() {
    let mut shell = opened_on_bobs_message();

    open_picker(&mut shell);
    send(
        &mut shell,
        Message::Cards(photon_iced::cards::CardsMsg::Dismiss),
    );

    assert!(!shows(&shell, PICKER_TITLE), "the picker stayed open");
}

#[test]
fn a_search_reacts_as_the_text_it_is() {
    let mut shell = opened_on_bobs_message();
    open_picker(&mut shell);
    let query = |text: &str| Message::EmojiPicker(EmojiPickerMsg::Query(text.to_owned()));
    send(&mut shell, query(" sounds  good "));
    // Enter reacts with an emoji only.
    send(&mut shell, Message::EmojiPicker(EmojiPickerMsg::Submit));
    assert!(shows(&shell, PICKER_TITLE), "a search with no match reacted");
    click(&mut shell, &react_with("sounds good"));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "sounds good 1"), "the text is not a reaction");

    open_picker(&mut shell);
    assert!(!support::says(&shell, "Recently used"), "a text is among the emoji");
    let long = "long ".repeat(9);
    send(&mut shell, query(&long));
    assert!(!shows(&shell, &react_with(long.trim())), "a long text is offered");
}
