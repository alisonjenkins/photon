//! What a frame costs with long lists: building, laying out and settling the timeline, the
//! room list and the member list, at several lengths. No window and no drawing, so the
//! numbers are the lists' own.
//!
//! `cargo run --release -p photon-iced --example list_cost`

use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::container;
use iced::{Element, Event, Fill, Settings, Size, Widget as _, window};
use iced_test::Simulator;
use photon_api::frontend::{MembersView as _, RoomListView as _, TimelineView as _};
use photon_api::members::{MemberGroup, MemberGroupVm, MemberRow, MembersVm};
use photon_api::navigation::NavVm;
use photon_api::rooms::{RoomRow, RoomsVm};
use photon_api::strings::MessageId;
use photon_api::timeline::{RowKind, TimelineRow, TimelineVm};
use photon_api::{EventId, RoomId, UserId};
use photon_iced::media::Pictures;
use photon_iced::members::MembersArea;
use photon_iced::room_list::RoomListArea;
use photon_iced::shell::Message;
use photon_iced::timeline::TimelineArea;

/// How many frames each number averages.
const FRAMES: u32 = 100;

const fn words(_: MessageId) -> &'static str {
    "words"
}

fn message(at: usize) -> TimelineRow {
    TimelineRow {
        id: format!("row{at}").into(),
        event_id: Some(EventId::new(format!("$event{at}"))),
        sender: "Alice".into(),
        sender_id: UserId::new("@alice:example.org"),
        avatar: None,
        time: "09:30".into(),
        body: format!("Message {at}: screen sharing with audio worked first time for me.").into(),
        status: None,
        cancel: None,
        day: None,
        thread: None,
        quote: None,
        quoted: None,
        reactions: Arc::from([]),
        edited: false,
        edit: None,
        redact: None,
        acts: photon_api::timeline::MessageActs::default(),
        attachment: None,
        poll: None,
        planned_call: None,
        kind: RowKind::Message,
        mentions_me: false,
        mentions: Arc::from([]),
        formatted: None,
        trust: None,
        readers: None,
        links: Arc::from([]),
    }
}

/// The mean time of a frame that changes nothing, as a video picture's is: `view` built, laid
/// out against the last frame's state, and brought up to date for a redraw.
fn frame<'a>(size: Size, view: impl Fn() -> Element<'a, Message>) -> (Duration, Duration) {
    let redraw = || Event::Window(window::Event::RedrawRequested(Instant::now()));
    let screen = || container(view()).width(Fill).height(Fill);
    let opened = Instant::now();
    let mut ui = Simulator::with_size(Settings::default(), size, screen());
    let _ = ui.simulate([redraw()]);
    let opened = opened.elapsed();
    let started = Instant::now();
    for _ in 0..FRAMES {
        ui = ui.rebuild(screen());
        let _ = ui.simulate([redraw()]);
    }
    let mean = started.elapsed().checked_div(FRAMES).unwrap_or_default();
    (opened, mean)
}

#[allow(clippy::print_stdout, reason = "the numbers are what it is run for")]
fn report(list: &str, rows: usize, (opened, mean): (Duration, Duration)) {
    println!("{list:9} {rows:5} rows: first {opened:>10.2?}, then {mean:>10.2?} a frame");
}

/// The mean time the list takes to show that a message moved its room, the last, to the top.
#[allow(clippy::print_stdout, reason = "the numbers are what it is run for")]
fn report_moves(area: &mut RoomListArea, mut rows: Vec<RoomRow>) {
    let count = rows.len();
    let mut spent = Duration::ZERO;
    for _ in 0..FRAMES {
        rows.rotate_right(1);
        if let Some(first) = rows.first_mut() {
            first.mentions = first.mentions.wrapping_add(1);
        }
        let shown: Arc<[RoomRow]> = rows.clone().into();
        let nav = Arc::new(NavVm {
            visible: rows.iter().map(|row| row.id.clone()).collect(),
            ..NavVm::default()
        });
        let started = Instant::now();
        area.show_rooms(&shown, &RoomsVm::default());
        area.show_nav(nav);
        spent = spent.saturating_add(started.elapsed());
    }
    let mean = spent.checked_div(FRAMES).unwrap_or_default();
    println!("rooms     {count:5} rows: {mean:>10.2?} for a room that moves to the top");
}

fn main() {
    let pictures = Pictures::default();
    for count in [50, 200, 1000, 4000] {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            at_start: true,
            rows: (0..count).map(message).collect(),
            ..TimelineVm::default()
        });
        let size = Size::new(900.0, 900.0);
        report(
            "timeline",
            count,
            frame(size, || area.view(&pictures, words)),
        );
    }
    for count in [30, 300, 1000] {
        let rows: Vec<RoomRow> = (0..count)
            .map(|at| {
                RoomRow::new(
                    RoomId::new(format!("!{at}:example.org")),
                    format!("Room {at}"),
                )
            })
            .collect();
        let mut area = RoomListArea::new(words);
        area.show_rooms(&rows.clone().into(), &RoomsVm::default());
        area.show_nav(Arc::new(NavVm {
            visible: rows.iter().map(|row| row.id.clone()).collect(),
            empty: None,
            ..NavVm::default()
        }));
        report(
            "rooms",
            count,
            frame(Size::new(280.0, 900.0), || area.view(&pictures)),
        );
        report_moves(&mut area, rows);
    }
    for count in [30, 300, 3000] {
        let members = (0..count)
            .map(|at| MemberRow {
                user: UserId::new(format!("@{at}:example.org")),
                name: format!("Person {at}").into(),
                avatar: None,
                is_me: false,
                presence: None,
            })
            .collect();
        let mut area = MembersArea::default();
        area.show_members(Some(&MembersVm {
            groups: Arc::from([MemberGroupVm {
                group: MemberGroup::Members,
                members,
            }]),
            count,
            loading: false,
            ..MembersVm::opening(RoomId::new("!room:example.org"))
        }));
        let view = || {
            area.view()
                .unwrap_or_else(|| iced::widget::Space::new().boxed())
        };
        report("members", count, frame(Size::new(400.0, 900.0), view));
    }
}
