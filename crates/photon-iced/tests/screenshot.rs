//! A picture of the screen, taken through the desktop and attached to the draft (B82).
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used)]

mod support;

use photon_api::drafts::DraftAttachment;
use photon_core::FakeCore;
use photon_iced::attach::Attachments;
use photon_iced::attach::MAX_ATTACH_BYTES;
use photon_iced::attach::Pasted;
use photon_iced::composer::ComposerMsg;
use photon_iced::composer::SCREENSHOT;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

fn picture() -> DraftAttachment {
    let pixels = [9, 9, 9, 255].repeat(8);
    photon_native::clipboard::from_rgba(4, 2, pixels, MAX_ATTACH_BYTES).expect("a PNG")
}

/// A shell with General open, whose desktop answers `taken`.
fn opened(taken: Pasted) -> Shell<FakeCore> {
    let client = client()
        .with_room(room("!general:example.org", "General"), Vec::new())
        .with_room(room("!random:example.org", "Random"), Vec::new());
    let desk = Attachments::new(
        || Box::pin(async { Ok(None) }),
        || Box::pin(async { Ok(None) }),
    )
    .with_screenshot(move || Box::pin(std::future::ready(taken.clone())));
    let mut shell = shell(client).with_attachments(desk);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");
    shell
}

fn open(shell: &mut Shell<FakeCore>, room: &str) {
    click(shell, room);
    send(shell, Message::CoreChanged);
}

fn attached(shell: &mut Shell<FakeCore>) -> Option<DraftAttachment> {
    shell.gui().composer_area().attachment().cloned()
}

#[test]
fn the_picture_waits_on_the_draft_to_be_sent() {
    let mut shell = opened(Ok(Some(picture())));
    click(&mut shell, SCREENSHOT);
    assert_eq!(attached(&mut shell), Some(picture()));
}

#[test]
fn saying_no_attaches_nothing_and_a_failure_says_why() {
    let mut shell = opened(Ok(None));
    click(&mut shell, SCREENSHOT);
    assert_eq!(attached(&mut shell), None);

    let mut shell = opened(Err("this desktop takes no pictures".to_owned()));
    click(&mut shell, SCREENSHOT);
    assert_eq!(attached(&mut shell), None);
    assert!(shows(&shell, "this desktop takes no pictures"));
    // It can be tried again.
    click(&mut shell, SCREENSHOT);
}

#[test]
fn a_picture_that_comes_late_goes_to_the_room_it_was_asked_in() {
    let mut shell = opened(Ok(None));
    let asked = shell.gui().composer_area().draft().cloned().expect("a draft");
    open(&mut shell, "Random");
    let taken = ComposerMsg::ScreenshotTaken {
        draft: asked,
        taken: Ok(Some(picture())),
    };
    send(&mut shell, Message::Composer(taken));
    assert_eq!(attached(&mut shell), None, "it went to the wrong room");
    open(&mut shell, "General");
    assert_eq!(attached(&mut shell), Some(picture()));
}
