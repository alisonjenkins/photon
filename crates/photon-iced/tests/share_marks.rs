//! Drawing and pointing on a shared screen: the button, the pointer over the picture, and what
//! is asked of the call.

#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use iced::{Event, Point, mouse};
use iced_test::simulator;
use photon_api::calls::{CallStatus, CallVm, LinkQuality, ParticipantRow};
use photon_api::frames::{CpuPicture, FrameSink as _, FrameTarget, VideoTrack};
use photon_api::frontend::CallView as _;
use photon_api::ids::{DeviceId, UserId};
use photon_api::share::ShareMarkVm;
use photon_api::share_zoom::Point as At;
use photon_core::FakeCallCommand;
use photon_iced::call::CallArea;
use photon_iced::share_marks::{DRAW, STOP_DRAWING};
use photon_iced::shell::Message;
use photon_iced::stage::StageMsg;
use photon_iced::tile_chrome::Faces;
use support::{click, client, room, send, settle_shows, shell_with_port};

fn share() -> FrameTarget {
    FrameTarget {
        user: UserId::new("@alice:example.org"),
        device: DeviceId::new("PC"),
        track: VideoTrack::Screen,
    }
}

/// The call with `share` on the stage, 640 by 360, and `marks` on it.
fn area(marks: Vec<ShareMarkVm>) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: Arc::from([ParticipantRow {
            user: share().user,
            speaking: false,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: LinkQuality::Fine,
        }]),
        share_marks: marks.into(),
        ..CallVm::default()
    });
    area.frames().show_picture(
        &share(),
        CpuPicture::rgba(photon_types::VideoFrame {
            width: 64,
            height: 36,
            data: vec![0x80; 64 * 36 * 4],
            timestamp_us: 0,
        }),
    );
    area
}

/// What a press at `from`, a move to `to` and letting go there asks of the stage. The places
/// are measured from the middle of the window, in shares of its width.
fn drag(area: &CallArea, from: f32, to: f32) -> Vec<StageMsg> {
    let mut ui = simulator(area.view(&Faces::default()));
    let at = |across: f32| Point::new(1024.0 * (0.5 + across), 400.0);
    ui.point_at(at(from));
    let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    ui.point_at(at(to));
    let _ = ui.simulate([
        Event::Mouse(mouse::Event::CursorMoved { position: at(to) }),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    ui.into_messages()
        .filter_map(|message| match message {
            Message::Stage(message) => Some(message),
            _ => None,
        })
        .collect()
}

fn shows(area: &CallArea, words: &str) -> bool {
    simulator(area.view(&Faces::default())).find(words).is_ok()
}

fn draw_on(area: &mut CallArea) {
    let messages: Vec<Message> = {
        let mut ui = simulator(area.view(&Faces::default()));
        ui.click(DRAW).expect("the Draw button");
        ui.into_messages().collect()
    };
    for message in messages {
        if let Message::Stage(message) = message {
            area.stage_update(message);
        }
    }
}

#[test]
fn the_pointer_draws_only_while_drawing_is_on() {
    let mut area = area(Vec::new());
    let marks = |messages: &[StageMsg]| {
        messages
            .iter()
            .any(|message| matches!(message, StageMsg::Mark(..)))
    };
    assert!(!marks(&drag(&area, -0.1, 0.1)), "it drew before being asked to");

    draw_on(&mut area);
    assert!(shows(&area, STOP_DRAWING));
    let drawn = drag(&area, -0.1, 0.1);
    let [StageMsg::Mark(on, line)] = drawn.as_slice() else {
        panic!("one line, and no click on the tile: {drawn:?}");
    };
    assert_eq!(on, &share());
    let (first, last) = (line.first().expect("a start"), line.last().expect("an end"));
    assert!(first.x < 0.5 && last.x > 0.5, "{line:?}");
    assert!((first.x + last.x - 1.0).abs() < 0.05, "{line:?}");
    assert!((first.y - last.y).abs() < 0.01, "{line:?}");

    area.stage_update(StageMsg::Draw(share()));
    assert!(shows(&area, DRAW));
    assert!(!marks(&drag(&area, -0.1, 0.1)), "it still draws");
}

#[test]
fn a_click_points_at_one_place() {
    let mut area = area(Vec::new());
    draw_on(&mut area);
    let drawn = drag(&area, 0.0, 0.0);
    let [StageMsg::Mark(_, line)] = drawn.as_slice() else {
        panic!("one mark: {drawn:?}");
    };
    assert_eq!(line.len(), 1, "{line:?}");
}

#[test]
fn a_tile_somebody_drew_on_still_takes_a_click() {
    let area = area(vec![ShareMarkVm {
        by: UserId::new("@bob:example.org"),
        on: share(),
        line: Arc::from([At::new(0.2, 0.2), At::new(0.8, 0.8)]),
    }]);
    let _ = simulator(area.view(&Faces::default())).snapshot(&iced::Theme::Dark);
    let asked = drag(&area, 0.0, 0.0);
    assert!(
        matches!(asked.as_slice(), [StageMsg::Focus(_)]),
        "{asked:?}"
    );
}

#[test]
fn a_line_drawn_on_a_share_goes_to_the_call() {
    let (mut shell, port) =
        shell_with_port(client().with_room(room("!general:example.org", "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "Share screen");
    port.set_call_sharers(&[share().user.as_str()]);
    // The share is offered once the call has heard of it.
    settle_shows(&mut shell, "Watch");
    let line = vec![At::new(0.25, 0.5), At::new(0.75, 0.5)];
    send(&mut shell, Message::Stage(StageMsg::Mark(share(), line)));
    let asked = |command: &FakeCallCommand| match command {
        FakeCallCommand::MarkShare(mark) => Some(mark.line.clone()),
        _ => None,
    };
    let drawn: Vec<_> = port.call_commands().iter().filter_map(asked).collect();
    assert_eq!(drawn, [vec![(2_500, 5_000), (7_500, 5_000)]]);
}
