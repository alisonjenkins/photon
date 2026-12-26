//! Emoji typed by name in the composer (spec 021 M15): the list a `:name` opens, and the emoji
//! a closed `:name:` becomes.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use iced::widget::text_editor::{Action, Edit, Motion};
use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::DraftsApi;
use photon_api::emoji::{EmojiPick, EmojiSuggestion, EmojiSuggestions, Suggested};
use photon_core::FakeCore;
use photon_iced::composer::{ComposerMsg, FIELD_ID};
use photon_iced::emoji_suggestions::{EmojiSuggester, EmojiSuggestionMsg};
use photon_iced::emoticon::Source;
use photon_iced::media::Pictures;
use photon_iced::playing::Clock;
use photon_iced::shell::{Message, Shell};
use support::keyboard::{Key, Keyboard};
use support::{client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

fn draft() -> DraftId {
    DraftId::Composer(RoomId::new(GENERAL))
}

fn list(start: usize, found: &[(&'static str, &str)]) -> EmojiSuggestions {
    EmojiSuggestions {
        start,
        end: start.saturating_add(3),
        spaced: false,
        unencrypted: false,
        results: found
            .iter()
            .map(|(glyph, code)| EmojiSuggestion {
                shows: Suggested::Glyph(glyph),
                shortcode: (*code).to_owned(),
            })
            .collect(),
    }
}

fn three(start: usize) -> EmojiSuggestions {
    list(start, &[("🎉", "tada"), ("🌮", "taco"), ("🚕", "taxi")])
}

const fn source(pictures: &Pictures) -> Source<'_> {
    Source {
        pictures,
        clock: Clock::Shared,
    }
}

fn open() -> EmojiSuggester {
    let mut suggester = EmojiSuggester::default();
    suggester.show(&draft(), Some(three(0)));
    suggester
}

fn lit(suggester: &EmojiSuggester) -> Option<&str> {
    suggester
        .rows()
        .find_map(|(found, lit)| lit.then_some(found.shortcode.as_str()))
}

#[test]
fn the_list_shows_each_emoji_beside_its_name_and_a_click_picks_it() {
    let suggester = open();
    let id = draft();
    let mut ui = iced_test::simulator(suggester.view(Some(&id), source(&Pictures::default())).expect("open"));
    for shown in ["🎉", ":tada:", "🌮", ":taco:"] {
        assert!(ui.find(shown).is_ok(), "the list does not show {shown}");
    }
    assert!(ui.click(":taco:").is_ok());
    assert_eq!(
        ui.into_messages().collect::<Vec<_>>(),
        [EmojiSuggestionMsg::Pick(1)]
    );
}

#[test]
fn the_arrows_move_the_highlight_and_wrap() {
    let mut suggester = open();
    assert_eq!(lit(&suggester), Some("tada"));
    assert_eq!(suggester.update(EmojiSuggestionMsg::Up), None);
    assert_eq!(lit(&suggester), Some("taxi"));
    assert_eq!(suggester.update(EmojiSuggestionMsg::Down), None);
    assert_eq!(lit(&suggester), Some("tada"));
    let _ = suggester.update(EmojiSuggestionMsg::Down);
    suggester.show(&draft(), Some(three(0)));
    assert_eq!(lit(&suggester), Some("taco"), "the same results moved it");
    assert_eq!(
        suggester.update(EmojiSuggestionMsg::PickHighlighted),
        Some((
            draft(),
            EmojiPick {
                start: 0,
                end: 3,
                text: "🌮 ".to_owned(),
                custom: None,
            }
        ))
    );
    assert!(!suggester.is_open(Some(&draft())), "a pick left it open");
    let _ = suggester.update(EmojiSuggestionMsg::Down);
    suggester.show(&draft(), Some(list(0, &[("🎉", "tada"), ("🌮", "taco")])));
    assert_eq!(
        lit(&suggester),
        Some("tada"),
        "a new list starts at its top"
    );
}

#[test]
fn escape_closes_the_list_until_the_next_colon() {
    let mut suggester = open();
    let id = draft();
    assert_eq!(suggester.update(EmojiSuggestionMsg::Dismiss), None);
    assert!(!suggester.is_open(Some(&id)));
    suggester.show(&id, Some(three(0)));
    assert!(
        !suggester.is_open(Some(&id)),
        "the same : reopened the list"
    );
    suggester.show(&id, Some(three(8)));
    assert!(suggester.is_open(Some(&id)), "a new : did not reopen it");
}

#[test]
fn a_list_for_another_draft_is_not_drawn() {
    let suggester = open();
    let other = DraftId::Composer(RoomId::new("!other:example.org"));
    assert!(suggester.view(Some(&other), source(&Pictures::default())).is_none());
    assert!(suggester.view(None, source(&Pictures::default())).is_none());
}

/// Signed in, with General open.
fn in_general() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    shell
}

fn act(shell: &mut Shell<FakeCore>, action: Action) {
    send(shell, Message::Composer(ComposerMsg::Edit(action)));
}

fn write(shell: &mut Shell<FakeCore>, text: &str) {
    for c in text.chars() {
        act(shell, Action::Edit(Edit::Insert(c)));
    }
}

fn written(shell: &Shell<FakeCore>) -> String {
    shell.core().draft(&draft()).text.to_string()
}

#[test]
fn typing_the_closing_colon_puts_the_emoji_in_the_message() {
    let mut shell = in_general();
    write(&mut shell, "x ray :arrow-up");
    assert!(
        shows(&shell, ":arrow_up:"),
        "no list while the name is typed"
    );
    write(&mut shell, ":");
    assert_eq!(written(&shell), "x ray ⬆️");
    assert!(!shows(&shell, ":arrow_up:"), "the list stayed open");
    write(&mut shell, "!");
    assert_eq!(written(&shell), "x ray ⬆️!", "the caret is after the emoji");
}

#[test]
fn a_pick_replaces_the_name_and_typing_goes_on_after_it() {
    let mut shell = in_general();
    write(&mut shell, "go :rocke");
    send(
        &mut shell,
        Message::EmojiSuggestion(EmojiSuggestionMsg::PickHighlighted),
    );
    write(&mut shell, "now");
    assert_eq!(written(&shell), "go 🚀 now");
    assert!(!shows(&shell, ":rocket:"));
}

#[test]
fn pasted_text_and_times_stay_as_they_were() {
    let mut shell = in_general();
    let pasted = Arc::new(":tada:".to_owned());
    act(&mut shell, Action::Edit(Edit::Paste(pasted)));
    assert_eq!(written(&shell), ":tada:");
    write(&mut shell, " at 10:100:");
    assert_eq!(written(&shell), ":tada: at 10:100:");
}

#[test]
fn moving_the_caret_off_the_name_closes_the_list() {
    let mut shell = in_general();
    write(&mut shell, "go :rocke");
    assert!(shows(&shell, ":rocket:"));
    act(&mut shell, Action::Move(Motion::Home));
    assert!(!shows(&shell, ":rocket:"));
}

/// Press `key` in the window and run what it starts.
fn press(shell: &mut Shell<FakeCore>, keys: &mut Keyboard, key: Key) {
    for message in keys.press(shell.view(), key) {
        send(shell, message);
    }
}

/// General with `text` written in its composer, and a keyboard whose focus is there.
fn typing(text: &str) -> (Shell<FakeCore>, Keyboard) {
    let mut shell = in_general();
    write(&mut shell, text);
    let mut keys = Keyboard::new();
    keys.focus(shell.view(), FIELD_ID);
    (shell, keys)
}

#[test]
fn tab_or_enter_in_the_field_accepts_the_highlighted_emoji() {
    for key in [Key::Tab, Key::Enter] {
        let (mut shell, mut keys) = typing(":rocke");
        press(&mut shell, &mut keys, key);
        assert_eq!(written(&shell), "🚀 ", "{key:?} did not accept");
        press(&mut shell, &mut keys, Key::Enter);
        assert_eq!(written(&shell), "", "Enter after {key:?} did not send");
    }
}

#[test]
fn the_arrows_choose_and_escape_leaves_the_name_to_be_sent() {
    let (mut shell, mut keys) = typing(":arrow_u");
    press(&mut shell, &mut keys, Key::Down);
    press(&mut shell, &mut keys, Key::Tab);
    let second = written(&shell);
    assert!(
        !second.is_empty() && second != "⬆️ ",
        "Down did nothing: {second}"
    );

    let (mut shell, mut keys) = typing(":rocke");
    press(&mut shell, &mut keys, Key::Escape);
    assert!(!shows(&shell, ":rocket:"), "the list stayed open");
    assert_eq!(written(&shell), ":rocke");
    press(&mut shell, &mut keys, Key::Enter);
    assert_eq!(written(&shell), "", "Enter did not send");
}
