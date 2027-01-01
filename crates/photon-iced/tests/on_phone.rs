//! The back key on a phone, over the real core and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use iced::{Size, window};
use photon_core::FakeCore;
use photon_iced::panels::{PanelMsg, Rooms};
use photon_iced::phone::{Bars, Phone};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

const UPRIGHT: Size = Size::new(400.0, 850.0);
const SIDEWAYS: Size = Size::new(850.0, 400.0);

/// A signed-in shell of `size` with "General" open, and how often it left the app.
fn in_general(size: Size) -> (Shell<FakeCore>, Arc<AtomicUsize>) {
    let left = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&left);
    let phone = Phone::new(Bars::default, move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let rooms = client().with_room(room("!general:example.org", "General"), Vec::new());
    let mut shell = shell(rooms).with_phone(phone);
    send(&mut shell, Message::Panels(PanelMsg::Resized(size)));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, left)
}

fn back(shell: &mut Shell<FakeCore>) {
    send(shell, Message::Escape(window::Id::unique()));
}

fn rooms(shell: &mut Shell<FakeCore>) -> Rooms {
    shell.gui().panels().place(false).rooms
}

#[test]
fn back_goes_from_a_panel_to_the_room_to_the_list_and_out() {
    let (mut shell, left) = in_general(UPRIGHT);
    click(&mut shell, "More");
    click(&mut shell, "Room info");
    assert!(shows(&shell, "Close room info"), "the panel did not open");
    back(&mut shell);
    assert!(!shows(&shell, "Close room info"), "the panel stayed open");
    assert_eq!(rooms(&mut shell), Rooms::Away, "one press closed two things");

    back(&mut shell);
    assert_eq!(rooms(&mut shell), Rooms::Drawer, "the list did not open");
    assert_eq!(left.load(Ordering::Relaxed), 0, "left from a room");

    back(&mut shell);
    assert_eq!(left.load(Ordering::Relaxed), 1, "stayed on the list");
}

#[test]
fn back_leaves_at_once_where_the_list_is_beside_the_room() {
    let (mut shell, left) = in_general(SIDEWAYS);
    back(&mut shell);
    assert_eq!(left.load(Ordering::Relaxed), 1);
}

#[test]
fn back_leaves_from_the_sign_in_page() {
    let left = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&left);
    let mut shell = shell(client()).with_phone(Phone::new(Bars::default, move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    send(&mut shell, Message::Panels(PanelMsg::Resized(UPRIGHT)));
    back(&mut shell);
    assert_eq!(left.load(Ordering::Relaxed), 1);
}
