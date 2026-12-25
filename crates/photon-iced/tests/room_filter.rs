//! Filtering the room list in the iced window (spec 021 S11), over the real core and its
//! in-memory back-end.
#![allow(clippy::panic)]

mod support;

use iced_test::simulator;
use photon_api::navigation::{NavigationApi, RoomFilter, RoomSort};
use photon_client::{RoomKind, RoomMarks, RoomSummary, RoomTag, UnreadCounts};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_client::fake::{FakeClient, Operation};
use photon_iced::room_filter::{
    BUTTON, FAVOURITES_EVERYWHERE, FilterMsg, HIDE_SPACES, MARK_ALL_READ, SHOW_SPACES,
};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell, shows};

fn listed() -> Shell<FakeCore> {
    listed_with().0
}

fn listed_with() -> (Shell<FakeCore>, FakeClient) {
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
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, client)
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

#[test]
fn the_menu_marks_every_listed_room_read_and_then_has_nothing_to_mark() {
    let (mut shell, client) = listed_with();
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, MARK_ALL_READ);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(client.receipts_sent("!busy:example.org"), 1);
    assert!(!shows(&shell, "Favourites"), "the menu stayed open");
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    assert!(!shows(&shell, MARK_ALL_READ), "it offers to mark nothing");
}

#[test]
fn a_refused_mark_says_so_in_the_menu() {
    let (mut shell, client) = listed_with();
    client.fail_next(Operation::MarkRead, "down");
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, MARK_ALL_READ);
    assert!(shows(&shell, "Marking the room read failed. The log has details."));
    assert!(shows(&shell, MARK_ALL_READ), "it cannot be tried again");
}

#[test]
fn the_menu_sorts_the_list_by_name_and_back() {
    let mut shell = listed();
    let order = |shell: &Shell<FakeCore>| shell.core().navigation().snapshot().visible.clone();
    let newest = order(&shell);
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, RoomSort::Name.label());
    let names: Vec<String> = order(&shell).iter().map(ToString::to_string).collect();
    assert_eq!(names, ["!busy:example.org", "!quiet:example.org"]);
    assert!(!shows(&shell, "Favourites"), "the menu stayed open");
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, RoomSort::Newest.label());
    assert_eq!(order(&shell), newest);
}

#[test]
fn a_heading_folds_its_rooms_away_and_shows_them_again() {
    let marked = |tag: RoomTag| RoomMarks {
        tag,
        ..RoomMarks::default()
    };
    let client = client()
        .with_room(room("!plain:example.org", "Plain"), Vec::new())
        .with_room(
            RoomSummary {
                marks: marked(RoomTag::LowPriority),
                unread: UnreadCounts {
                    messages: 4,
                    notifications: 4,
                    highlights: 0,
                },
                ..room("!old:example.org", "Old club")
            },
            Vec::new(),
        );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Old club") && shows(&shell, "Rooms"));

    click(&mut shell, "Low priority");
    assert!(!shows(&shell, "Old club"), "its room still shows");
    assert!(shows(&shell, "4"), "the heading does not say what is new");
    assert!(shows(&shell, "Plain"), "another section folded");

    click(&mut shell, "Low priority");
    assert!(shows(&shell, "Old club"));
}

#[test]
fn the_menu_shows_the_favourites_in_every_list() {
    let mut shell = listed();
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, FAVOURITES_EVERYWHERE);
    let everywhere = |shell: &Shell<FakeCore>| {
        let nav = shell.core().navigation().snapshot();
        nav.favourites_everywhere
    };
    assert!(everywhere(&shell));
    assert!(!shows(&shell, FAVOURITES_EVERYWHERE), "the menu stayed open");
    send(&mut shell, Message::RoomFilter(FilterMsg::Open));
    click(&mut shell, FAVOURITES_EVERYWHERE);
    assert!(!everywhere(&shell));
}
