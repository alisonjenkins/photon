//! Sharing only a part of a screen: the menu beside the share button, and the card.

#![allow(clippy::expect_used)]

mod support;

use iced_test::simulator;
use photon_api::calls::CallVm;
use photon_api::frames::{CpuPicture, FrameSink as _, FrameTarget, VideoTrack};
use photon_api::ids::{DeviceId, UserId};
use photon_api::share::{ShareFlow, ShareVm, SharedAudio, SharedVideo};
use photon_api::share_cut::{ShareCut, SharePart, ShareSends};
use photon_api::share_zoom::Point;
use photon_core::call::controls::CutShare;
use photon_core::{FakeCallCommand, FakePort};
use photon_iced::call_bar::SHARE_MENU;
use photon_iced::cards::CardsMsg;
use photon_iced::share_part::{SharePartArea, SharePartMsg};
use photon_iced::shell::{Message, Shell};
use photon_iced::video::VideoFrames;
use support::{click, client, room, send, settle_hides, settle_shows, shell_with_port, shows};

const TITLE: &str = "Share a part of your screen";

fn in_a_call() -> (Shell<photon_core::FakeCore>, FakePort) {
    let (mut shell, port) =
        shell_with_port(client().with_room(room("!general:example.org", "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "Share screen");
    (shell, port)
}

/// Pick `row` from the menu beside the share button.
fn pick(shell: &mut Shell<photon_core::FakeCore>, row: &str) {
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        assert!(
            ui.click(iced_test::selector::id(SHARE_MENU)).is_ok(),
            "no caret"
        );
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
    click(shell, row);
}

/// What was asked of the share, in order.
fn asked(port: &FakePort) -> Vec<FakeCallCommand> {
    port.call_commands()
        .into_iter()
        .filter(|command| {
            matches!(
                command,
                FakeCallCommand::CutShare(_)
                    | FakeCallCommand::ShareScreen
                    | FakeCallCommand::StopShare
            )
        })
        .collect()
}

#[test]
fn a_part_is_marked_before_anything_goes_out() {
    let (mut shell, port) = in_a_call();
    pick(&mut shell, "Only a part of one…");
    settle_shows(&mut shell, TITLE);
    assert!(!shows(&shell, "Share this part"), "no part is marked yet");

    click(&mut shell, "Left half");
    click(&mut shell, "Share this part");
    settle_hides(&mut shell, TITLE);
    assert_eq!(
        asked(&port),
        [
            FakeCallCommand::CutShare(CutShare::Hold),
            FakeCallCommand::ShareScreen,
            FakeCallCommand::CutShare(CutShare::Send(Some(SharePart::LEFT_HALF))),
        ]
    );

    pick(&mut shell, "All of it");
    let whole = FakeCallCommand::CutShare(CutShare::Send(None));
    assert_eq!(asked(&port).last(), Some(&whole));
}

#[test]
fn cancel_stops_a_share_that_sent_nothing() {
    let (mut shell, port) = in_a_call();
    pick(&mut shell, "Only a part of one…");
    settle_shows(&mut shell, TITLE);
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    settle_shows(&mut shell, "Share screen");
    assert!(!shows(&shell, TITLE));
    assert_eq!(asked(&port).last(), Some(&FakeCallCommand::StopShare));
}

#[test]
fn cancel_leaves_a_running_share_as_it_was() {
    let (mut shell, port) = in_a_call();
    pick(&mut shell, "A screen or window");
    settle_shows(&mut shell, "Stop sharing");
    pick(&mut shell, "Only a part of it…");
    settle_shows(&mut shell, TITLE);
    click(&mut shell, "Cancel");
    settle_hides(&mut shell, TITLE);
    assert!(shows(&shell, "Stop sharing"), "the share goes on");
    assert_eq!(
        asked(&port),
        [
            FakeCallCommand::ShareScreen,
            FakeCallCommand::CutShare(CutShare::Choose(true)),
            FakeCallCommand::CutShare(CutShare::Choose(false)),
        ]
    );
}

#[test]
fn a_drag_over_the_picture_marks_the_part_under_it() {
    use iced::{Event, mouse};

    let own = FrameTarget {
        user: UserId::new("@me:example.org"),
        device: DeviceId::new("PC"),
        track: VideoTrack::Screen,
    };
    let call = CallVm {
        local_share: Some(ShareVm {
            video: SharedVideo::Monitor {
                name: "DP-1".into(),
            },
            audio: SharedAudio::None,
            follow_active_tab: false,
            transcoded: false,
            audio_can_change: false,
            cut: ShareCut {
                sends: ShareSends::Nothing,
                choosing: true,
            },
            flow: ShareFlow::Running,
        }),
        own_screen: Some(own.clone()),
        ..CallVm::default()
    };
    let mut frames = VideoFrames::default();
    frames.show_picture(
        &own,
        CpuPicture::rgba(photon_types::VideoFrame {
            width: 64,
            height: 40,
            data: vec![0x80; 64 * 40 * 4],
            timestamp_us: 0,
        }),
    );
    let area = SharePartArea::default();
    let card = area.card(&call, &frames).expect("a card");
    let mut ui = simulator(card);
    // The picture is 640 by 400 at the card's left edge, right above the presets.
    let presets = ui.find("Left half").expect("the presets").bounds();
    let bottom = presets.y - 12.0 - 5.0;
    let from = iced::Point::new(160.0, bottom - 200.0);
    let to = iced::Point::new(480.0, bottom - 100.0);
    ui.point_at(from);
    let _ = ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(
        mouse::Button::Left,
    ))]);
    ui.point_at(to);
    let _ = ui.simulate([
        Event::Mouse(mouse::Event::CursorMoved { position: to }),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    let marked: Vec<SharePart> = ui
        .into_messages()
        .filter_map(|message| match message {
            Message::SharePart(SharePartMsg::Mark(part)) => Some(part),
            _ => None,
        })
        .collect();
    assert_eq!(marked.len(), 1, "{marked:?}");
    let part = marked.first().expect("a part");
    let near = |at: Point, x: f32, y: f32| (at.x - x).abs() < 0.02 && (at.y - y).abs() < 0.02;
    assert!(near(part.start(), 0.25, 0.5), "{part:?}");
    assert!(near(part.end(), 0.75, 0.75), "{part:?}");
}
