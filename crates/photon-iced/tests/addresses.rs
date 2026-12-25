//! A room's addresses in its panel in the iced window (spec 021 R10), over the real core and
//! its in-memory back-end.

mod support;

use photon_client::RoomPowers;
use photon_core::FakeCore;
use photon_iced::addresses::AddressesMsg;
use photon_iced::room_info::RoomInfoMsg;
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

/// The addresses of General are open in its panel.
fn in_general(edit_room: bool) -> Shell<FakeCore> {
    let mut general = room(GENERAL, "General");
    general.powers = RoomPowers {
        edit_room,
        ..RoomPowers::default()
    };
    let mut shell = shell(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Room info");
    click(&mut shell, "Addresses");
    shell
}

fn add(shell: &mut Shell<FakeCore>, address: &str) {
    let typed = AddressesMsg::Type(address.to_owned());
    send(shell, Message::RoomInfo(RoomInfoMsg::Addresses(typed)));
    click(shell, "Add address");
}

#[test]
fn an_address_is_added_made_main_and_removed() {
    let mut shell = in_general(true);
    assert!(shows(&shell, "This room has no address."));
    add(&mut shell, "general");
    assert!(shows(&shell, "#general:example.org (main)"));
    add(&mut shell, "lobby");
    assert!(shows(&shell, "#lobby:example.org"));
    click(&mut shell, "Make main");
    assert!(shows(&shell, "#lobby:example.org (main)") && shows(&shell, "#general:example.org"));
    click(&mut shell, "Remove address");
    assert!(!shows(&shell, "#lobby:example.org (main)"));
}

#[test]
fn an_address_that_cannot_be_is_explained() {
    let mut shell = in_general(true);
    add(&mut shell, "two words");
    assert!(shows(
        &shell,
        "An address is one word, without spaces or colons."
    ));
}

#[test]
fn the_room_is_put_in_the_public_list_and_taken_out() {
    let mut shell = in_general(true);
    click(&mut shell, "Put it in the list");
    assert!(shows(
        &shell,
        "Anyone can find this room in the public room list."
    ));
    click(&mut shell, "Take it out of the list");
    assert!(shows(&shell, "This room is not in the public room list."));
}

#[test]
fn without_the_power_the_addresses_are_only_read() {
    let mut shell = in_general(false);
    assert!(shows(&shell, "This room has no address."));
    assert!(!shows(&shell, "Add address") && !shows(&shell, "Put it in the list"));
    click(&mut shell, "Addresses");
    assert!(!shows(&shell, "This room has no address."));
}
