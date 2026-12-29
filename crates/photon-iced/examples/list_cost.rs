//! What a frame costs with long lists: building, laying out and settling the timeline, the
//! room list and the member list, at several lengths. No window and no drawing, so the
//! numbers are the lists' own. A second timeline has what real rooms have (pictures, links,
//! formatted words, days), and what each wake of the core costs with it.
//!
//! `cargo run --release -p photon-iced --example list_cost`

use std::collections::HashMap;
use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::container;
use iced::{Element, Event, Fill, Settings, Size, Widget as _, window};
use iced_test::Simulator;
use photon_api::Observable;
use photon_api::formatted::{Block, FormattedBody, TextRun, TextStyle};
use photon_api::frontend::{MembersView as _, RoomListView as _, TimelineView as _};
use photon_api::link_previews::{LinkPreview, LinkPreviewsVm};
use photon_api::links::LinkSpan;
use photon_api::media::{
    Download, MediaApi, MediaFailed, MediaKey, Picture, PictureRequest, PictureSize, PictureState,
    SavedFile,
};
use photon_api::members::{MemberGroup, MemberGroupVm, MemberRow, MembersVm};
use photon_api::navigation::NavVm;
use photon_api::rooms::{RoomRow, RoomsVm};
use photon_api::session::BoxFuture;
use photon_api::strings::MessageId;
use photon_api::timeline::{Attachment, RowKind, TimelineRow, TimelineVm};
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
        continues: false,
        links: Arc::from([]),
    }
}

/// [`message`] as in a room people use: 40 of them write, half of what they say is formatted,
/// one in ten is a picture and one in ten a link, and a day has 40 messages.
fn mixed(at: usize) -> TimelineRow {
    let mut row = message(at);
    row.avatar = Some(format!("mxc://example.org/person{}", at % 40).into());
    row.day = at.is_multiple_of(40).then(|| format!("Day {}", at / 40).into());
    match at % 10 {
        3 => {
            row.attachment = Some(Attachment::Image {
                name: "cat.png".into(),
                key: format!("mxc://example.org/picture{at}").into(),
                width: Some(960),
                height: Some(720),
                moves: false,
            });
        }
        7 => {
            let href: Arc<str> = format!("https://example.org/{at}").into();
            row.body = Arc::clone(&href);
            row.links = Arc::from([LinkSpan {
                start: 0,
                end: href.len(),
                href,
                name: None,
            }]);
        }
        even if even.is_multiple_of(2) => {
            let run = TextRun {
                text: Arc::clone(&row.body),
                style: TextStyle::default(),
                link: None,
                spoiler: None,
                emoticon: None,
            };
            row.formatted = Some(FormattedBody {
                blocks: Arc::from([Block::Paragraph(Arc::from([run]))]),
            });
        }
        _ => {}
    }
    row
}

/// What the links of `rows` lead to.
fn previews(room: &RoomId, rows: &[TimelineRow]) -> LinkPreviewsVm {
    let card = |link: &LinkSpan| {
        let preview = LinkPreview {
            title: "A page".into(),
            opens: "example.org".into(),
            site: None,
            description: None,
            picture: None,
        };
        (Arc::clone(&link.href), preview)
    };
    let links = rows.iter().flat_map(|row| row.links.iter());
    LinkPreviewsVm {
        room: Some(room.clone()),
        cards: Arc::new(links.map(card).collect::<HashMap<_, _>>()),
    }
}

/// Has every picture at once, as large as asked for, all sharing their pixels.
struct Loaded(Arc<[u8]>);

impl MediaApi for Loaded {
    fn picture(&self, _: &MediaKey, size: PictureSize) -> PictureRequest {
        let (width, height) = match size {
            PictureSize::Avatar => (96, 96),
            _ => (960, 720),
        };
        let picture = Picture {
            width,
            height,
            rgba: Arc::clone(&self.0),
        };
        PictureRequest {
            state: Arc::new(Observable::new(PictureState::Ready(picture), || {})),
            load: None,
        }
    }

    fn downloads(&self) -> Arc<Observable<Vec<Download>>> {
        Arc::new(Observable::new(Vec::new(), || {}))
    }

    fn saving_line(&self, requested: &str) -> String {
        requested.to_owned()
    }

    fn save_file(
        &self,
        _: &MediaKey,
        _: &str,
    ) -> Result<BoxFuture<Result<SavedFile, MediaFailed>>, MediaFailed> {
        Err(MediaFailed::NoDownloads)
    }

    fn open_saved(&self, _: &SavedFile) -> Result<(), MediaFailed> {
        Err(MediaFailed::NoDownloads)
    }

    fn show_saved(&self, _: &SavedFile) -> Result<(), MediaFailed> {
        Err(MediaFailed::NoDownloads)
    }
}

/// The mean time of `work`.
fn each(mut work: impl FnMut()) -> Duration {
    let started = Instant::now();
    for _ in 0..FRAMES {
        work();
    }
    started.elapsed().checked_div(FRAMES).unwrap_or_default()
}

/// A timeline of `count` [`mixed`] messages: a frame, and the parts of a wake of the core.
#[allow(clippy::print_stdout, reason = "the numbers are what it is run for")]
fn mixed_timeline(count: usize) {
    let room = RoomId::new("!room:example.org");
    let rows: Arc<[TimelineRow]> = (0..count).map(mixed).collect();
    let mut area = TimelineArea::default();
    area.previews = previews(&room, &rows);
    let mut vm = TimelineVm {
        room: Some(room),
        at_start: true,
        rows,
        ..TimelineVm::default()
    };
    area.show_timeline(&vm);
    let media = Loaded(Arc::from(vec![0; 960 * 720 * 4]));
    let mut pictures = Pictures::default();
    // The window asks for what came near the view once it has been drawn.
    let size = Size::new(900.0, 900.0);
    let redraw = Event::Window(window::Event::RedrawRequested(Instant::now()));
    let screen = container(area.view(&pictures, words)).width(Fill).height(Fill);
    let mut ui = Simulator::with_size(Settings::default(), size, screen);
    let _ = ui.simulate([redraw]);
    let asked: Vec<Message> = ui.into_messages().collect();
    for message in asked {
        if let Message::Timeline(message) = message {
            let _ = area.update(message);
        }
    }
    let _ = pictures.want(&media, area.wanted_pictures());
    let held: usize = area
        .wanted_pictures()
        .iter()
        .map(|wanted| pictures.bytes(wanted))
        .sum();

    report("mixed", count, frame(size, || area.view(&pictures, words)));
    let built = each(|| drop(black_box(area.view(&pictures, words))));
    let wanted = each(|| {
        pictures.settle();
        let _ = pictures.want(&media, area.wanted_pictures());
    });
    let mut typing = false;
    let told = each(|| {
        typing = !typing;
        vm.typing = typing.then(|| Arc::from("Bob")).into_iter().collect();
        area.show_timeline(&vm);
    });
    println!(
        "  of it view {built:.2?}; a wake: pictures {wanted:.2?}, typing {told:.2?}; \
         {} MiB of pictures held",
        held / (1024 * 1024)
    );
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
    for count in [200, 1000, 4000] {
        mixed_timeline(count);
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
            frame(Size::new(280.0, 900.0), || area.view(&pictures, None)),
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
            area.view(&pictures)
                .unwrap_or_else(|| iced::widget::Space::new().boxed())
        };
        report("members", count, frame(Size::new(400.0, 900.0), view));
    }
}
