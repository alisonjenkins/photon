//! Control of a shared screen (spec 021 B41): asking, what the mouse and keyboard do over the
//! picture, and the sharer's card.

#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod support;

use iced::keyboard;
use iced::keyboard::key::{Code, NativeCode, Physical};
use iced::{Event, Point, mouse, window};
use iced_test::simulator;
use photon_api::calls::{CallStatus, CallVm};
use photon_api::frames::{CpuPicture, FrameSink as _, FrameTarget, VideoTrack};
use photon_api::frontend::CallView as _;
use photon_api::ids::{DeviceId, UserId};
use photon_api::screen_control::{ControlOf, PointerButton, ScreenAct, ScreenControlVm};
use photon_core::call::screen_control::{ControlRequest, ControlStatus};
use photon_core::{FakeCallCommand, FakeCore};
use photon_iced::call::CallArea;
use photon_iced::screen_control::{ASK, REFUSED, STOP, TAKE_BACK};
use photon_iced::shell::{Message, Shell};
use photon_iced::stage::StageMsg;
use photon_iced::tile_chrome::Faces;
use support::{
    click, client, room, send, settle_hides, settle_shows, settle_until, shell_with_port,
};

fn share() -> FrameTarget {
    FrameTarget {
        user: UserId::new("@alice:example.org"),
        device: DeviceId::new("PC"),
        track: VideoTrack::Screen,
    }
}

/// The call with Alice's screen on the stage, and `of` as how far this user is with it.
fn area(of: ControlOf) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        control: ScreenControlVm {
            of,
            ..ScreenControlVm::default()
        },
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

#[test]
fn the_button_says_how_far_it_is() {
    for (of, words) in [
        (ControlOf::Nobody, ASK),
        (ControlOf::Asked(share()), TAKE_BACK),
        (ControlOf::Refused(share()), REFUSED),
        (ControlOf::Theirs(share()), STOP),
    ] {
        let area = area(of);
        let mut ui = simulator(area.view(&Faces::default()));
        ui.click(words).unwrap_or_else(|_| panic!("no {words:?}"));
        let pressed: Vec<_> = ui.into_messages().collect();
        assert!(
            matches!(&pressed[..], [Message::Stage(StageMsg::Control(on))] if *on == share()),
            "{words:?}: {pressed:?}"
        );
    }
}

#[test]
fn ones_own_screen_offers_no_control() {
    let mut area = area(ControlOf::Nobody);
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        own_screen: Some(share()),
        ..CallVm::default()
    });
    let mut ui = simulator(area.view(&Faces::default()));
    assert!(ui.find(ASK).is_err());
}

fn key(code: Code, down: bool) -> Event {
    let key = keyboard::Key::Unidentified;
    let modified_key = key.clone();
    let physical_key = Physical::Code(code);
    let location = keyboard::Location::Standard;
    let modifiers = keyboard::Modifiers::empty();
    Event::Keyboard(if down {
        keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
            text: Some("a".into()),
            repeat: false,
        }
    } else {
        keyboard::Event::KeyReleased {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
        }
    })
}

const PRESS: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
const RELEASE: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

fn redraw() -> Event {
    Event::Window(window::Event::RedrawRequested(std::time::Instant::now()))
}

/// What the stage is asked while `events` happen over the screen this user controls. A place
/// moves the pointer first, in shares of the window's width from the picture's middle.
fn hands(events: Vec<(Option<f32>, Event)>) -> Vec<StageMsg> {
    let area = area(ControlOf::Theirs(share()));
    let mut ui = simulator(area.view(&Faces::default()));
    for (place, event) in events {
        if let Some(across) = place {
            let position = Point::new(1024.0 * (0.5 + across), 400.0);
            ui.point_at(position);
            let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
        }
        let _ = ui.simulate([event]);
    }
    ui.into_messages()
        .filter_map(|message| match message {
            Message::Stage(message) => Some(message),
            _ => None,
        })
        .collect()
}

fn acts(asked: &[StageMsg]) -> Vec<ScreenAct> {
    asked
        .iter()
        .flat_map(|message| match message {
            StageMsg::Act(acts) => acts.clone(),
            other => panic!("asked {other:?}"),
        })
        .collect()
}

#[test]
fn nothing_is_passed_on_before_the_picture_is_clicked() {
    let wheel = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    let asked = hands(vec![
        (Some(0.0), redraw()),
        (None, key(Code::KeyA, true)),
        (None, key(Code::KeyA, false)),
        (None, wheel),
    ]);
    assert!(
        !asked
            .iter()
            .any(|message| matches!(message, StageMsg::Act(_) | StageMsg::LetGo)),
        "{asked:?}"
    );
}

#[test]
fn a_click_takes_the_mouse_and_keyboard_there() {
    let asked = hands(vec![
        (Some(0.0), PRESS),
        (Some(0.1), redraw()),
        (Some(0.2), RELEASE),
        (None, key(Code::KeyA, true)),
        (None, key(Code::KeyA, false)),
    ]);
    let acts = acts(&asked);
    let left = |down| ScreenAct::Button {
        button: PointerButton::Left,
        down,
    };
    let [
        ScreenAct::Move(start, _),
        pressed,
        ScreenAct::Move(middle, _),
        ScreenAct::Move(end, _),
        released,
        a_down,
        a_up,
    ] = acts[..]
    else {
        panic!("{acts:?}");
    };
    assert!((4_990..=5_010).contains(&start), "{start}");
    assert!(start < middle && middle < end);
    assert_eq!([pressed, released], [left(true), left(false)]);
    let a = |down| ScreenAct::Key { code: 30, down };
    assert_eq!([a_down, a_up], [a(true), a(false)]);
}

#[test]
fn a_click_elsewhere_or_leaving_the_window_gives_them_back() {
    let corner = Some(-0.499);
    for (place, end) in [
        (corner, PRESS),
        (None, Event::Window(window::Event::Unfocused)),
    ] {
        let asked = hands(vec![
            (Some(0.0), PRESS),
            (None, key(Code::ShiftLeft, true)),
            (place, end.clone()),
            (None, key(Code::KeyA, true)),
        ]);
        let let_go = asked.iter().position(|message| *message == StageMsg::LetGo);
        let let_go = let_go.unwrap_or_else(|| panic!("{end:?}: {asked:?}"));
        let later = &asked[let_go + 1..];
        assert!(
            !later
                .iter()
                .any(|message| matches!(message, StageMsg::Act(_))),
            "{end:?}: {later:?}"
        );
    }
}

#[test]
fn an_unknown_key_is_neither_passed_on_nor_used_here() {
    let mut unknown = key(Code::KeyA, true);
    if let Event::Keyboard(keyboard::Event::KeyPressed { physical_key, .. }) = &mut unknown {
        *physical_key = Physical::Unidentified(NativeCode::Unidentified);
    }
    let asked = hands(vec![(Some(0.0), PRESS), (None, unknown)]);
    assert_eq!(asked.len(), 1, "{asked:?}");
}

fn show(shell: &Shell<FakeCore>, control: ControlStatus) {
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.control = control;
    calls.publish_detail(detail);
}

#[test]
fn the_sharer_is_asked_and_can_stop_them() {
    let general = room("!general:example.org", "General");
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    let alice = || "@alice:example.org".to_owned();
    let wanted = |request: ControlRequest| {
        let command = FakeCallCommand::ControlScreen(request);
        port.call_commands().contains(&command)
    };

    for (answer, request) in [
        ("Not now", ControlRequest::Refuse(alice())),
        ("Allow", ControlRequest::Allow(alice())),
    ] {
        show(
            &shell,
            ControlStatus {
                asking: vec![alice()],
                ..ControlStatus::default()
            },
        );
        settle_shows(&mut shell, "alice asks to control your screen.");
        settle_shows(&mut shell, "@alice:example.org");
        click(&mut shell, answer);
        settle_until(&mut shell, "the answer", |_| wanted(request.clone()));
    }

    show(
        &shell,
        ControlStatus {
            controlled_by: Some(alice()),
            ..ControlStatus::default()
        },
    );
    settle_shows(&mut shell, "alice uses your mouse and keyboard.");
    click(&mut shell, "Stop them");
    settle_until(&mut shell, "the stop", |_| wanted(ControlRequest::TakeBack));
    show(&shell, ControlStatus::default());
    settle_hides(&mut shell, "alice uses your mouse and keyboard.");

    let a = ScreenAct::Key {
        code: 30,
        down: true,
    };
    send(&mut shell, Message::Stage(StageMsg::Act(vec![a])));
    send(&mut shell, Message::Stage(StageMsg::LetGo));
    settle_until(&mut shell, "the acts", |_| {
        wanted(ControlRequest::Act(vec![a])) && wanted(ControlRequest::LetGo)
    });
}
