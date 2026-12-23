//! Filtering the room list in the iced window (spec 021 S11), over the real core and its
//! in-memory back-end.
#![allow(clippy::panic)]

mod support;

use iced_test::simulator;
use photon_api::navigation::RoomFilter;
use photon_client::{RoomKind, RoomSummary, UnreadCounts};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::room_filter::{BUTTON, FilterMsg, HIDE_SPACES, SHOW_SPACES};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

fn listed() -> Shell<FakeCore> {
    let quiet = room("!quiet:example.org", "Quiet");
    let busy = RoomSummary {
        unread: UnreadCounts {
            messages: 2,
            notifications: 2,
            highlights: 0,
        },
        ..room("!busy:example.org", "Busy")
    };
    let bob = RoomSummary {
        kind: RoomKind::Direct,
        ..room("!bob:example.org", "Bob")
    };
    let client = client()
        .with_room(quiet, Vec::new())
        .with_room(busy, Vec::new())
        .with_room(bob, Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn listed_names(shell: &Shell<FakeCore>) -> Vec<bool> {
    ["Quiet", "Busy", "Bob"].map(|name| shows(shell, name)).into()
}

#[test]
fn the_button_opens_a_menu_and_a_pick_filters_the_list_and_closes_it() {
    let mut shell = listed();
    assert_eq!(listed_names(&shell), [true, true, false]);
    let pressed: Vec<Message> = {
        let mut ui = simulator(shell.view());
        assert!(ui.click(iced_test::selector::id(BUTTON)).is_ok());
        ui.into_messages().collect()
    };
    assert_eq!(pressed, [Message::RoomFilter(FilterMsg::Open)]);
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, "Unread");
    assert_eq!(listed_names(&shell), [false, true, false]);
    assert!(!shows(&shell, "Favourites"), "the menu stayed open");
    assert!(shows(&shell, "Unread"), "the button does not say the filter");
}

#[test]
fn a_filter_with_nothing_to_show_says_so() {
    let mut shell = listed();
    let pick = FilterMsg::Pick(RoomFilter::Mentions);
    send(&mut shell, Message::RoomFilter(pick));
    assert_eq!(listed_names(&shell), [false; 3]);
    assert!(shows(&shell, "No rooms here match the filter."));
}

#[test]
fn escape_closes_the_menu_and_keeps_the_filter() {
    let mut shell = listed();
    let pick = FilterMsg::Pick(RoomFilter::People);
    send(&mut shell, Message::RoomFilter(pick));
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    assert!(shows(&shell, "Favourites"), "the menu is closed");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Favourites"), "Escape left the menu open");
    assert_eq!(listed_names(&shell), [false, false, true]);
}

#[test]
fn the_menu_hides_the_spaces_bar_and_brings_it_back() {
    let mut shell = listed();
    assert!(shows(&shell, "@"), "the People entry is on the bar");
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, HIDE_SPACES);
    assert!(!shows(&shell, "@"), "the bar is still there");
    assert_eq!(listed_names(&shell), [true; 3], "every chat is listed");

    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, SHOW_SPACES);
    assert!(shows(&shell, "@"), "the bar did not come back");
    assert_eq!(listed_names(&shell), [true, true, false]);
}
