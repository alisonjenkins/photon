//! The composer's spelling check: what is marked, and the list a right-click or the Menu key
//! opens on a misspelled word.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::io;
use std::sync::Arc;

use iced::widget::text_editor::{Action, Edit, Motion};
use iced::{Event, Vector, mouse};
use photon_api::drafts::DraftsApi;
use photon_api::spelling::SpellingFixes;
use photon_api::{DraftId, RoomId};
use photon_client::RoomMember;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::composer::{ComposerMsg, FIELD_ID};
use photon_iced::shell::{Message, Shell};
use photon_iced::spelling::{Marks, Picked, SpellingMenu, SpellingMsg};
use photon_iced::suggestions::SuggestionKey;
use photon_platform::dictionaries::{Dictionaries, DictionaryFiles};
use support::{client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

struct Few;

impl Dictionaries for Few {
    fn languages(&self) -> Vec<String> {
        vec!["en_GB".to_owned()]
    }

    fn own_language(&self) -> Option<String> {
        Some("en_GB".to_owned())
    }

    fn read(&self, _language: &str) -> io::Result<DictionaryFiles> {
        Ok(DictionaryFiles {
            affixes: "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\n".to_owned(),
            words: "3\nhello\nthere\nthe\n".to_owned(),
        })
    }
}

fn draft() -> DraftId {
    DraftId::Composer(RoomId::new(GENERAL))
}

/// Signed in, with General open and a dictionary installed.
fn in_general() -> Shell<FakeCore> {
    opened(client().with_room(room(GENERAL, "General"), Vec::new()))
}

fn opened(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    shell.core().use_dictionaries(Arc::new(Few));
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

fn marked(shell: &mut Shell<FakeCore>) -> Vec<(usize, usize)> {
    let marks = shell.gui().composer_area().misspelled();
    marks.into_iter().map(|at| (at.start, at.end)).collect()
}

fn ask(shell: &mut Shell<FakeCore>) {
    send(shell, Message::Spelling(SpellingMsg::Ask(None)));
}

fn written(shell: &Shell<FakeCore>) -> String {
    shell.core().draft(&draft()).text.to_string()
}

#[test]
fn a_word_is_marked_once_it_is_written() {
    let mut shell = in_general();
    write(&mut shell, "teh");
    assert!(marked(&mut shell).is_empty(), "marked while it was typed");
    write(&mut shell, " there");
    assert_eq!(marked(&mut shell), vec![(0, 3)]);
    write(&mut shell, " helo");
    act(&mut shell, Action::Move(Motion::Left));
    assert_eq!(marked(&mut shell), vec![(0, 3), (10, 14)], "the caret left the end");
}

#[test]
fn a_correction_replaces_the_word() {
    let mut shell = in_general();
    write(&mut shell, "helo there");
    ask(&mut shell);
    assert!(!shows(&shell, "to my words"), "a list for a right word");
    act(&mut shell, Action::Move(Motion::DocumentStart));
    ask(&mut shell);
    assert!(shows(&shell, "Add \u{201c}helo\u{201d} to my words"));
    send(&mut shell, Message::Suggestion(SuggestionKey::Accept));
    assert_eq!(written(&shell), "hello there");
    assert!(marked(&mut shell).is_empty());
    assert!(!shows(&shell, "to my words"), "the list stayed open");
}

#[test]
fn a_right_click_puts_the_caret_in_the_word_it_hits() {
    let mut shell = in_general();
    write(&mut shell, "helo there");
    let messages: Vec<Message> = {
        let mut ui = iced_test::simulator(shell.view());
        let field = ui.find(iced::widget::Id::new(FIELD_ID)).expect("the field");
        let word = field.bounds().position() + Vector::new(24.0, 20.0);
        ui.point_at(word);
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        let _ = ui.simulate([press]);
        ui.into_messages().collect()
    };
    for message in messages {
        send(&mut shell, message);
    }
    assert!(shows(&shell, "Add \u{201c}helo\u{201d} to my words"));
}

#[test]
fn the_name_of_a_person_mentioned_is_not_marked() {
    let ada = RoomMember {
        power_level: 0,
        user_id: "@ada:example.org".to_owned(),
        display_name: Some("Ada Lovelace".to_owned()),
        avatar: None,
    };
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_members(GENERAL, vec![ada]);
    let mut shell = opened(client);
    write(&mut shell, "@ad");
    send(&mut shell, Message::Suggestion(SuggestionKey::Accept));
    write(&mut shell, "helo ");
    assert_eq!(written(&shell), "Ada Lovelace helo ");
    assert_eq!(marked(&mut shell), vec![(13, 17)]);
}

#[test]
fn an_added_word_is_no_longer_marked() {
    let mut shell = in_general();
    write(&mut shell, "Niri there");
    assert_eq!(marked(&mut shell), vec![(0, 4)]);
    act(&mut shell, Action::Move(Motion::DocumentStart));
    ask(&mut shell);
    send(&mut shell, Message::Suggestion(SuggestionKey::Previous));
    send(&mut shell, Message::Suggestion(SuggestionKey::Accept));
    assert!(marked(&mut shell).is_empty());
    assert_eq!(written(&shell), "Niri there");
}

#[test]
fn writing_or_escape_closes_the_list() {
    let mut shell = in_general();
    write(&mut shell, "helo there");
    act(&mut shell, Action::Move(Motion::DocumentStart));
    ask(&mut shell);
    assert!(shell.gui().suggesting());
    send(&mut shell, Message::Suggestion(SuggestionKey::Dismiss));
    assert!(!shell.gui().suggesting());
    ask(&mut shell);
    write(&mut shell, "a");
    assert!(!shell.gui().suggesting());
}

#[test]
fn the_highlight_wraps_through_the_corrections_and_the_row_that_adds_the_word() {
    let mut menu = SpellingMenu::default();
    let fixes = SpellingFixes {
        at: 0..3,
        word: "teh".into(),
        words: vec!["the".into(), "ten".into()],
    };
    menu.show(draft(), fixes.clone());
    let lit = |menu: &SpellingMenu| menu.rows().iter().position(|(_, lit)| *lit);
    menu.step(false);
    assert_eq!(lit(&menu), Some(2));
    menu.step(true);
    assert_eq!(lit(&menu), Some(0));
    menu.step(true);
    let picked = menu.pick(None);
    assert_eq!(picked, Some((draft(), Picked::Fix(0..3, "ten".into()))));
    assert_eq!(menu.pick(None), None, "the list was still open");
    menu.show(draft(), fixes);
    let picked = menu.pick(Some(2));
    assert_eq!(picked, Some((draft(), Picked::Learn("teh".into()))));
}

#[test]
fn marks_are_kept_by_line() {
    let text = "hé teh\n\nhelo";
    let wrong = [4..7, 9..13];
    let marks = Marks::new(text, &wrong);
    assert_eq!(marks.in_text(text), wrong);
    assert_eq!(Marks::new(text, &[]), Marks::default());
}
