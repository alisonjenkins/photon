//! The card that makes and changes a room's packs of custom emoji and stickers.
#![allow(clippy::expect_used)]

mod support;

use iced::window;
use photon_api::RoomId;
use photon_api::pack_editor::PackEdit;
use photon_api::pack_editor::PackEditorApi as _;
use photon_core::FakeCore;
use photon_iced::pack_editor::NEW;
use photon_iced::pack_editor::PackEditorMsg;
use photon_iced::pack_editor::SAVE;
use photon_iced::pack_editor::TITLE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";
const PETS: &str = r#"{"images":{"cat":{"url":"mxc://example.org/cat"}},"pack":{"display_name":"Pets"}}"#;

fn opened(may_change: bool) -> Shell<FakeCore> {
    let mut general = room(GENERAL, "General");
    general.powers.edit_room = may_change;
    let client = client()
        .with_room(general, Vec::new())
        .with_image_pack(GENERAL, "pets", PETS);
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, packs(PackEditorMsg::Open(RoomId::new(GENERAL))));
    shell
}

const fn packs(message: PackEditorMsg) -> Message {
    Message::PackEditor(message)
}

#[test]
fn a_pack_is_opened_changed_and_saved() {
    let mut shell = opened(true);
    assert!(shows(&shell, TITLE));
    assert!(shows(&shell, "1 picture"));
    click(&mut shell, "Change");
    assert!(!shows(&shell, SAVE), "nothing has changed");
    let name = PackEdit::Name("Animals".to_owned());
    send(&mut shell, packs(PackEditorMsg::Change(name)));
    support::draw(&mut shell);
    click(&mut shell, SAVE);
    assert!(shows(&shell, "Animals"));
    assert!(shows(&shell, NEW));
}

#[test]
fn a_pack_is_taken_away_only_once_that_is_confirmed() {
    let mut shell = opened(true);
    click(&mut shell, "Delete");
    click(&mut shell, "Keep it");
    assert!(shows(&shell, "Pets"));
    click(&mut shell, "Delete");
    click(&mut shell, "Take it out");
    assert!(!shows(&shell, "Pets"));
}

#[test]
fn escape_keeps_what_was_changed() {
    let mut shell = opened(true);
    click(&mut shell, NEW);
    let name = PackEdit::Name("Animals".to_owned());
    send(&mut shell, packs(PackEditorMsg::Change(name)));
    send(&mut shell, Message::Escape(window::Id::unique()));
    let vm = shell.core().room_packs().snapshot();
    let draft = vm.as_ref().as_ref().and_then(|vm| vm.draft.as_ref());
    assert!(draft.is_some_and(|draft| &*draft.name == "Animals"));
    click(&mut shell, "Back without saving");
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(!shows(&shell, TITLE));
}

#[test]
fn somebody_without_the_power_sees_the_packs_alone() {
    let shell = opened(false);
    assert!(shows(&shell, "Pets"));
    assert!(!shows(&shell, NEW));
    assert!(!shows(&shell, "Change"));
}
