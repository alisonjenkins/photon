//! The user's own text shortcuts: a short word turns into its longer text while they write.
#![allow(clippy::expect_used)]

mod support;

use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced_test::simulator;
use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::DraftsApi;
use photon_api::settings::SettingsApi;
use photon_core::FakeCore;
use photon_iced::composer::ComposerMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::client;
use support::room;
use support::send;
use support::shell;

const GENERAL: &str = "!general:example.org";

/// Signed in, with General open and one shortcut kept.
fn in_general() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    shell.core().offer_text_shortcuts();
    let brb = photon_api::settings::Edit::Text("brb = be right back".to_owned());
    let kept = shell.core().edit_setting("text-shortcuts", "new", brb);
    kept.expect("the shortcut is kept");
    support::sign_in(&mut shell);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    shell
}

fn act(shell: &mut Shell<FakeCore>, edit: Edit) {
    send(shell, Message::Composer(ComposerMsg::Edit(Action::Edit(edit))));
}

fn written(shell: &Shell<FakeCore>) -> String {
    let draft = DraftId::Composer(RoomId::new(GENERAL));
    shell.core().draft(&draft).text.to_string()
}

#[test]
fn a_short_word_is_written_in_full_and_writing_goes_on_after_it() {
    let mut shell = in_general();
    for letter in "ok brb, 5 min".chars() {
        act(&mut shell, Edit::Insert(letter));
    }
    assert_eq!(written(&shell), "ok be right back, 5 min");
}

#[test]
fn a_pasted_short_word_stays_as_it_is() {
    let mut shell = in_general();
    act(&mut shell, Edit::Paste("brb ".to_owned().into()));
    assert_eq!(written(&shell), "brb ");
}

#[test]
fn a_long_text_leaves_room_for_the_word_and_its_remove_button() {
    let mut shell = in_general();
    let long = format!("aaa = {}", "one two three ".repeat(12));
    let kept = shell
        .core()
        .edit_setting("text-shortcuts", "new", photon_api::settings::Edit::Text(long));
    kept.expect("the long shortcut is kept");
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    send(&mut shell, Message::Settings(SettingsMsg::Page("text-shortcuts")));

    let mut ui = simulator(shell.view());
    let word = ui.find("“aaa”").expect("the short word").bounds();
    assert!(word.width > 10.0, "the short word is squeezed away: {word:?}");
    // The first of the two rows, as they are sorted.
    let remove = ui.find("Remove").expect("its button").bounds();
    assert!(remove.width > 35.0, "the button is squeezed: {remove:?}");
}
