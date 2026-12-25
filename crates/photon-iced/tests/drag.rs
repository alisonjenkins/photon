//! Dragging rooms and spaces into place in the iced window, over the real core and its
//! in-memory back-end.

#![allow(clippy::expect_used, clippy::unreachable)]

mod support;

use iced::Event;
use iced::mouse;
use iced_test::simulator;
use photon_api::RoomId;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::navigation::RoomSection;
use photon_api::navigation::SectionVm;
use photon_api::room_menu::DropAt;
use photon_client::RoomKind;
use photon_client::RoomSummary;
use photon_client::RoomTag;
use photon_core::FakeCore;
use photon_iced::drag::DragMsg;
use photon_iced::drag::Dragged;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::client;
use support::room;
use support::send;
use support::shell;

fn id(name: &str) -> RoomId {
    RoomId::new(format!("!{name}:example.org"))
}

/// Signed in, with these spaces and these favourites.
fn with(spaces: &[&str], favourites: &[&str]) -> Shell<FakeCore> {
    let client = spaces.iter().fold(client(), |client, name| {
        let space = RoomSummary {
            kind: RoomKind::Space {
                children: Vec::new(),
            },
            ..room(id(name).as_str(), name)
        };
        client.with_room(space, Vec::new())
    });
    let client = favourites.iter().fold(client, |client, name| {
        let mut favourite = room(id(name).as_str(), name);
        favourite.marks.tag = RoomTag::Favourite;
        client.with_room(favourite, Vec::new())
    });
    // Headings show only when there are two of them.
    let client = client.with_room(room(id("plain").as_str(), "plain"), Vec::new());
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

/// Press on the words `from`, go to the words `to`, above or below their middle, and let go,
/// with the shell told of all that this sends. What it sent.
fn drag(shell: &mut Shell<FakeCore>, from: &str, to: &str, below: bool) -> Vec<Message> {
    let left = mouse::Button::Left;
    let mut ui = simulator(shell.view());
    let start = ui.find(from).expect("what is dragged").bounds().center();
    let onto = ui.find(to).expect("where to").bounds().center();
    let end = iced::Point::new(onto.x, if below { onto.y + 4.0 } else { onto.y - 4.0 });
    ui.point_at(start);
    let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(left))]);
    ui.point_at(end);
    let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: end })]);
    let mut sent: Vec<Message> = ui.into_messages().collect();
    for message in sent.clone() {
        send(shell, message);
    }
    let mut ui = simulator(shell.view());
    ui.point_at(end);
    let _ = ui.simulate([
        Event::Mouse(mouse::Event::CursorMoved { position: end }),
        Event::Mouse(mouse::Event::ButtonReleased(left)),
    ]);
    let dropped: Vec<Message> = ui.into_messages().collect();
    for message in dropped.clone() {
        send(shell, message);
    }
    send(shell, Message::Drag(DragMsg::End));
    send(shell, Message::CoreChanged);
    sent.extend(dropped);
    sent
}

/// The favourites, from the top.
fn listed(shell: &Shell<FakeCore>) -> Vec<RoomId> {
    let nav = shell.core().navigation().snapshot();
    let favourites = |section: &&SectionVm| section.section == RoomSection::Favourites;
    let section = nav.sections.iter().find(favourites);
    section.map(|section| section.rooms.to_vec()).unwrap_or_default()
}

fn on_rail(shell: &Shell<FakeCore>) -> Vec<String> {
    let nav = shell.core().navigation().snapshot();
    let spaces = nav
        .rail
        .iter()
        .filter(|item| matches!(item.entry, RailEntry::Space(_)));
    spaces.map(|item| item.title.to_string()).collect()
}

#[test]
fn a_favourite_is_dropped_above_another() {
    let mut shell = with(&[], &["alpha", "bravo", "charlie"]);
    let before = listed(&shell);
    let [first, _, last] = &*before else {
        unreachable!("three favourites are listed")
    };
    let name = |room: &RoomId| room.as_str().trim_start_matches('!').split(':').next().map(ToOwned::to_owned);
    let (top, bottom) = (name(first).unwrap_or_default(), name(last).unwrap_or_default());
    let sent = drag(&mut shell, &bottom, &top, false);
    let what = Dragged::Room(last.clone());
    assert_eq!(
        sent,
        [
            Message::Drag(DragMsg::Begin(what.clone())),
            Message::Drag(DragMsg::Drop {
                what,
                onto: Dragged::Room(first.clone()),
                at: DropAt::Above
            }),
        ],
        "a drag opens no room"
    );
    assert_eq!(listed(&shell).first(), Some(last));
}

#[test]
fn a_space_is_dropped_below_another() {
    let mut shell = with(&["Work", "Games", "Music"], &[]);
    assert_eq!(on_rail(&shell), ["Work", "Games", "Music"]);
    let _ = drag(&mut shell, "W", "G", true);
    assert_eq!(on_rail(&shell), ["Games", "Work", "Music"]);
}

#[test]
fn letting_go_where_it_began_or_elsewhere_moves_nothing() {
    let mut shell = with(&["Work", "Games"], &["alpha"]);
    // A favourite is not dropped under another heading.
    let sent = drag(&mut shell, "alpha", "plain", true);
    assert!(matches!(&*sent, [Message::Drag(DragMsg::Begin(_))]), "{sent:?}");
    // The pointer stays within a few pixels, which is a press.
    let sent = drag(&mut shell, "G", "G", true);
    assert!(!sent.iter().any(|sent| matches!(sent, Message::Drag(_))), "{sent:?}");
    assert_eq!(on_rail(&shell), ["Work", "Games"]);
}
