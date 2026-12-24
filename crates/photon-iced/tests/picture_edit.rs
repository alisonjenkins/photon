//! Editing a pasted picture before it is sent, over the real core.
#![allow(clippy::expect_used)]

mod support;

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::drafts::DraftAttachment;
use photon_api::drafts::DraftsApi;
use photon_api::picture_edit::Spot;
use photon_core::FakeCore;
use photon_iced::attach::MAX_ATTACH_BYTES;
use photon_iced::cards::CardsMsg;
use photon_iced::composer::ComposerMsg;
use photon_iced::picture_edit::BLACK_OUT;
use photon_iced::picture_edit::CANCEL;
use photon_iced::picture_edit::CROP;
use photon_iced::picture_edit::DONE;
use photon_iced::picture_edit::EDIT;
use photon_iced::picture_edit::PictureEditMsg;
use photon_iced::picture_edit::TURN;
use photon_iced::picture_edit::UNDO;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open, with a grey picture of 40 by 20 pasted and its card open.
fn editing() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    let grey = [9, 9, 9, 255].repeat(40 * 20);
    let picture = photon_native::clipboard::from_rgba(40, 20, grey, MAX_ATTACH_BYTES);
    let pasted = Ok(Some(picture.expect("a PNG")));
    send(&mut shell, Message::Composer(ComposerMsg::Pasted(pasted)));
    click(&mut shell, EDIT);
    shell
}

fn edit(shell: &mut Shell<FakeCore>, message: PictureEditMsg) {
    send(shell, Message::Composer(ComposerMsg::EditPicture(message)));
}

fn drag(shell: &mut Shell<FakeCore>, from: Spot, to: Spot) {
    edit(shell, PictureEditMsg::Move(from));
    edit(shell, PictureEditMsg::Press);
    edit(shell, PictureEditMsg::Move(to));
    edit(shell, PictureEditMsg::Release);
}

fn attached(shell: &Shell<FakeCore>) -> DraftAttachment {
    let draft = DraftId::Composer(RoomId::new(GENERAL));
    shell.core().draft(&draft).attachment.expect("an attachment")
}

fn pixels(shell: &Shell<FakeCore>) -> image::RgbaImage {
    let file = attached(shell).bytes;
    image::load_from_memory(&file).expect("a picture").into_rgba8()
}

#[test]
fn done_puts_the_edited_picture_on_the_message() {
    let mut shell = editing();
    click(&mut shell, BLACK_OUT);
    drag(&mut shell, Spot { x: 0, y: 0 }, Spot { x: 9, y: 9 });
    click(&mut shell, CROP);
    drag(&mut shell, Spot { x: 0, y: 0 }, Spot { x: 29, y: 14 });
    click(&mut shell, TURN);
    click(&mut shell, DONE);

    assert!(!shows(&shell, DONE), "the card stayed");
    let made = pixels(&shell);
    assert_eq!(made.dimensions(), (15, 30));
    // The corner blacked out is at the top right after the turn.
    assert_eq!(made.get_pixel(14, 0).0, [0, 0, 0, 255]);
    assert_eq!(made.get_pixel(0, 29).0, [9, 9, 9, 255]);
}

#[test]
fn undo_takes_an_edit_back_and_done_with_none_keeps_the_file() {
    let mut shell = editing();
    let before = attached(&shell);
    assert!(!shows(&shell, UNDO));
    click(&mut shell, TURN);
    click(&mut shell, UNDO);
    assert!(!shows(&shell, UNDO));
    click(&mut shell, DONE);
    assert!(!shows(&shell, DONE));
    assert_eq!(attached(&shell), before);
}

#[test]
fn cancel_and_escape_leave_the_picture_as_it_was() {
    let mut shell = editing();
    let before = attached(&shell);
    click(&mut shell, TURN);
    click(&mut shell, CANCEL);
    assert!(!shows(&shell, DONE));
    click(&mut shell, EDIT);
    click(&mut shell, TURN);
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, DONE));
    assert_eq!(attached(&shell), before);
}
