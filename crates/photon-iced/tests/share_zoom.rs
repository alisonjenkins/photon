//! Zooming into a watched screen: the keys, the wheel over the tile, the stage's zoom state
//! and the zoom bar, drawn without a window.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use iced::widget::shader::Program;
use iced::{Event, Rectangle, Size, keyboard, mouse};
use iced_test::simulator;
use photon_api::calls::ParticipantRow;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::ids::{DeviceId, UserId};
use photon_api::share_zoom::{Point, ShareZoom};
use photon_iced::share_zoom::{ZoomMsg, ZoomableTile, bar, zoom_key};
use photon_iced::shell::Message;
use photon_iced::stage::{Slot, Stage, StageMsg};
use photon_iced::tile::VideoTile;
use photon_iced::video::{Picture, PictureFormat};

fn target(name: &str, track: VideoTrack) -> FrameTarget {
    FrameTarget {
        user: UserId::new(format!("@{name}:example.org")),
        device: DeviceId::new("DEVICE"),
        track,
    }
}

fn screen() -> FrameTarget {
    target("alice", VideoTrack::Screen)
}

fn key(character: &str, modifiers: keyboard::Modifiers) -> keyboard::Event {
    let key = keyboard::Key::Character(character.into());
    keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }
}

fn step_of(event: keyboard::Event) -> Option<ZoomMsg> {
    match zoom_key(event) {
        Some(Message::ZoomKey(step)) => Some(step),
        _ => None,
    }
}

#[test]
fn ctrl_equals_and_ctrl_minus_zoom_and_ctrl_zero_fits() {
    let ctrl = keyboard::Modifiers::CTRL;
    assert_eq!(step_of(key("=", ctrl)), Some(ZoomMsg::In));
    assert_eq!(step_of(key("+", ctrl)), Some(ZoomMsg::In));
    assert_eq!(step_of(key("-", ctrl)), Some(ZoomMsg::Out));
    assert_eq!(step_of(key("0", ctrl)), Some(ZoomMsg::Fit));
}

#[test]
fn the_keys_do_nothing_without_ctrl_so_typing_is_left_alone() {
    let none = keyboard::Modifiers::empty();
    for typed in ["=", "+", "-", "0", "a"] {
        assert_eq!(step_of(key(typed, none)), None, "{typed:?} typed");
    }
    assert_eq!(step_of(key("a", keyboard::Modifiers::CTRL)), None);
}

fn tile(zoom: ShareZoom) -> ZoomableTile {
    let picture = Picture {
        format: PictureFormat::Rgba,
        width: 160,
        height: 90,
        planes: vec![vec![0; 160 * 90 * 4]],
        generation: 1,
    };
    ZoomableTile::new(
        VideoTile::new(screen(), Arc::new(picture)),
        screen(),
        zoom,
        (160, 90),
    )
}

const BOUNDS: Rectangle = Rectangle {
    x: 0.0,
    y: 0.0,
    width: 160.0,
    height: 90.0,
};

const fn wheel() -> Event {
    Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    })
}

const fn over(x: f32, y: f32) -> mouse::Cursor {
    mouse::Cursor::Available(iced::Point::new(x, y))
}

/// What the tile publishes for `event`, with `held` modifier keys down, and whether it took
/// the event.
fn wheeled(
    zoom: ShareZoom,
    held: keyboard::Modifiers,
    cursor: mouse::Cursor,
) -> Option<(StageMsg, bool)> {
    let tile = tile(zoom);
    let mut state = keyboard::Modifiers::empty();
    assert!(
        tile.update(
            &mut state,
            &Event::Keyboard(keyboard::Event::ModifiersChanged(held)),
            BOUNDS,
            cursor
        )
        .is_none()
    );
    let (message, _, status) = tile
        .update(&mut state, &wheel(), BOUNDS, cursor)?
        .into_inner();
    Some((message?, status == iced::event::Status::Captured))
}

#[test]
fn ctrl_and_the_wheel_over_the_tile_zoom_about_the_pointer() {
    let (message, taken) = wheeled(ShareZoom::FIT, keyboard::Modifiers::CTRL, over(40.0, 45.0))
        .expect("the wheel zooms");
    assert!(taken, "the zoom takes the wheel");
    assert!(
        matches!(message, StageMsg::Zoom(_, ZoomMsg::Wheel { .. })),
        "expected a wheel zoom, got {message:?}"
    );
    let StageMsg::Zoom(
        target,
        ZoomMsg::Wheel {
            notches,
            at,
            ctrl,
            shift,
        },
    ) = message
    else {
        return;
    };
    assert_eq!(target, screen());
    assert!((notches - 1.0).abs() < 1e-6);
    assert!(
        (at.x - 0.25).abs() < 1e-5 && (at.y - 0.5).abs() < 1e-5,
        "{at:?}"
    );
    assert!(ctrl && !shift);
}

#[test]
fn the_pointer_is_placed_on_the_picture_not_the_letterbox() {
    // A picture twice as wide as its tile is tall fills the width and half the height.
    let at = photon_iced::share_zoom::point_on_picture(
        iced::Point::new(50.0, 50.0),
        Size::new(100.0, 100.0),
        [1.0, 0.5],
    );
    assert!(
        (at.x - 0.5).abs() < 1e-6 && (at.y - 0.5).abs() < 1e-6,
        "{at:?}"
    );
    let bar = photon_iced::share_zoom::point_on_picture(
        iced::Point::new(50.0, 5.0),
        Size::new(100.0, 100.0),
        [1.0, 0.5],
    );
    assert!(
        bar.y.abs() < 1e-6,
        "above the picture is its top edge: {bar:?}"
    );
}

#[test]
fn the_plain_wheel_is_left_alone_until_the_picture_is_zoomed() {
    let none = keyboard::Modifiers::empty();
    assert!(wheeled(ShareZoom::FIT, none, over(40.0, 45.0)).is_none());
    let zoomed = ShareZoom::FIT.zoomed(4.0, Point::MIDDLE);
    let (message, taken) = wheeled(zoomed, none, over(40.0, 45.0)).expect("pans");
    assert!(taken);
    assert!(matches!(
        message,
        StageMsg::Zoom(
            _,
            ZoomMsg::Wheel {
                ctrl: false,
                shift: false,
                ..
            }
        )
    ));
}

#[test]
fn the_wheel_off_the_tile_does_nothing() {
    let outside = over(400.0, 45.0);
    assert!(wheeled(ShareZoom::FIT, keyboard::Modifiers::CTRL, outside).is_none());
    assert!(
        wheeled(
            ShareZoom::FIT,
            keyboard::Modifiers::CTRL,
            mouse::Cursor::Unavailable
        )
        .is_none()
    );
}

fn watching(stage: &mut Stage, step: ZoomMsg) {
    stage.update(StageMsg::Zoom(screen(), step));
}

#[test]
fn the_stage_keeps_a_zoom_for_each_screen_and_fit_forgets_it() {
    let mut stage = Stage::default();
    assert_eq!(stage.zoom_of(&screen()), ShareZoom::FIT);
    watching(&mut stage, ZoomMsg::In);
    assert!((stage.zoom_of(&screen()).scale - 1.25).abs() < 1e-5);
    assert_eq!(
        stage.zoom_of(&target("bob", VideoTrack::Screen)),
        ShareZoom::FIT,
        "another screen is not zoomed"
    );
    watching(&mut stage, ZoomMsg::Fit);
    assert_eq!(stage.zoom_of(&screen()), ShareZoom::FIT);
}

#[test]
fn the_wheel_message_zooms_about_the_pointer_and_keeps_it_there() {
    let mut stage = Stage::default();
    let at = Point::new(0.2, 0.3);
    watching(
        &mut stage,
        ZoomMsg::Wheel {
            notches: 2.0,
            at,
            ctrl: true,
            shift: false,
        },
    );
    let zoom = stage.zoom_of(&screen());
    let view = zoom.view();
    let under_x = at.x.mul_add(view.size().x, view.min.x);
    let under_y = at.y.mul_add(view.size().y, view.min.y);
    assert!((under_x - at.x).abs() < 1e-5 && (under_y - at.y).abs() < 1e-5);
}

fn person(name: &str) -> ParticipantRow {
    ParticipantRow {
        user: UserId::new(format!("@{name}:example.org")),
        speaking: false,
        microphone_muted: false,
    }
}

#[test]
fn the_keys_act_on_the_only_screen_or_the_focused_one() {
    let people = [person("alice"), person("bob")];
    let alice = Slot::Video(screen());
    let bob = Slot::Video(target("bob", VideoTrack::Screen));
    let camera = Slot::Video(target("alice", VideoTrack::Camera));
    let mut stage = Stage::default();

    assert_eq!(
        stage.zoomable(&[alice.clone(), camera.clone()], &people),
        Some(screen())
    );
    assert_eq!(stage.zoomable(std::slice::from_ref(&camera), &people), None);
    assert_eq!(
        stage.zoomable(&[alice.clone(), bob.clone()], &people),
        None,
        "two screens and no focus: nothing to pick"
    );
    stage.update(StageMsg::Focus(bob.clone()));
    assert_eq!(
        stage.zoomable(&[alice, bob], &people),
        Some(target("bob", VideoTrack::Screen))
    );
    stage.update(StageMsg::Focus(camera.clone()));
    assert_eq!(
        stage.zoomable(&[camera], &people),
        None,
        "a camera is not zoomed"
    );
}

fn pressed(zoom: &ShareZoom, label: &str) -> Vec<StageMsg> {
    let mut ui = simulator(bar(&screen(), zoom));
    assert!(ui.click(label).is_ok(), "no {label:?} on the zoom bar");
    ui.into_messages().collect()
}

#[test]
fn the_bar_reads_the_zoom_and_its_buttons_step_it() {
    let zoomed = ShareZoom::FIT.zoomed(1.5, Point::MIDDLE);
    assert!(simulator(bar(&screen(), &zoomed)).find("150%").is_ok());
    for (label, step) in [
        ("\u{2212}", ZoomMsg::Out),
        ("+", ZoomMsg::In),
        ("Fit", ZoomMsg::Fit),
    ] {
        assert_eq!(
            pressed(&zoomed, label),
            [StageMsg::Zoom(screen(), step)],
            "{label:?}"
        );
    }
}
