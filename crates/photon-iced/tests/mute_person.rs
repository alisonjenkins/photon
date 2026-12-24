//! Muting someone from their card in the iced window (spec 021 R7), over the real core and its
//! in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::UserId;
use photon_core::FakeCore;
use photon_iced::muted::MUTE;
use photon_iced::muted::UNMUTE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::{USER, click, client, send, shell, shows};

const BOB: &str = "@bob:example.org";

fn signed_in() -> Shell<FakeCore> {
    let mut shell = shell(client());
    support::sign_in(&mut shell);
    shell
}

#[test]
fn someone_is_muted_and_heard_again_from_their_card() {
    let mut shell = signed_in();
    send(&mut shell, Message::OpenProfile(UserId::new(BOB)));
    click(&mut shell, MUTE);
    assert!(shows(&shell, UNMUTE));
    click(&mut shell, UNMUTE);
    assert!(shows(&shell, MUTE));
}

#[test]
fn ones_own_card_does_not_offer_it() {
    let mut shell = signed_in();
    send(&mut shell, Message::OpenProfile(UserId::new(USER)));
    assert!(shows(&shell, "This is you"));
    assert!(!shows(&shell, MUTE));
}
