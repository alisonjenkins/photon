//! Zooming into a watched screen: the keys, the wheel over the tile, the stage's zoom state
//! and the zoom bar, drawn without a window.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use photon_types::{VideoFrame, VideoPicture};
use iced::advanced::widget::Operation;
use iced::advanced::widget::operation::{Focusable, Outcome, TextInput};
use iced::widget::shader::Program;
use iced::{Event, Rectangle, Size, keyboard, mouse};
use iced_test::simulator;
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::frontend::CallView;
use photon_api::ids::{DeviceId, UserId};
use photon_api::share_zoom::{Point, ShareZoom};
use photon_core::call::frames::show;
use photon_iced::call::CallArea;
use photon_iced::gpu::GpuSlot;
use photon_iced::share_zoom::{ZoomMsg, ZoomableTile, bar, typing_in_a_field, zoom_key};
use photon_iced::shell::Message;
use photon_iced::stage::{Slot, Stage, StageMsg};
use photon_iced::tile::VideoTile;
use photon_iced::video::VideoFrames;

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

/// A widget's focus, as the zoom keys' field check sees it.
struct Focus(bool);

impl Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.0
    }
    fn focus(&mut self) {
        self.0 = true;
    }
    fn unfocus(&mut self) {
        self.0 = false;
    }
}

/// A one-line text field's text, as the field check sees it.
struct Line;

impl TextInput for Line {
    fn text(&self) -> iced::advanced::text::Fragment<'_> {
        "".into()
    }
    fn move_cursor_to_front(&mut self) {}
    fn move_cursor_to_end(&mut self) {}
    fn move_cursor_to(&mut self, _position: iced::advanced::text::Position) {}
    fn select_all(&mut self) {}
    fn select_range(
        &mut self,
        _start: iced::advanced::text::Position,
        _end: iced::advanced::text::Position,
    ) {
    }
}

/// One widget in a tree the field check walks.
enum Widget {
    /// A text editor, like the composer: it reports its focus, then its text.
    Editor { focused: bool },
    /// A one-line field: it reports its text, then its focus.
    Field { focused: bool },
    /// One of the app's buttons: it reports focus with no id.
    Button { focused: bool },
}

fn typing_in(widgets: &[Widget]) -> bool {
    let mut check = typing_in_a_field();
    for (row, widget) in (0_u16..).zip(widgets) {
        let top = 30.0 * f32::from(row);
        let bounds = Rectangle::new(iced::Point::new(0.0, top), Size::new(200.0, 24.0));
        match *widget {
            Widget::Editor { focused } => {
                check.focusable(None, bounds, &mut Focus(focused));
                check.text_input(None, bounds, &mut Line);
            }
            Widget::Field { focused } => {
                check.text_input(None, bounds, &mut Line);
                check.focusable(None, bounds, &mut Focus(focused));
            }
            Widget::Button { focused } => check.focusable(None, bounds, &mut Focus(focused)),
        }
    }
    match check.finish() {
        Outcome::Some(typing) => Some(typing),
        _ => None,
    }
    .expect("the field check always answers")
}

#[test]
fn a_zoom_key_belongs_to_a_focused_composer_or_text_field() {
    assert!(
        typing_in(&[
            Widget::Button { focused: false },
            Widget::Editor { focused: true }
        ]),
        "Ctrl+= in the focused composer is typing, not a zoom"
    );
    assert!(
        typing_in(&[
            Widget::Field { focused: true },
            Widget::Button { focused: false }
        ]),
        "Ctrl+= in a focused one-line field is typing, not a zoom"
    );
}

#[test]
fn a_zoom_key_zooms_when_no_text_field_has_focus() {
    assert!(!typing_in(&[]), "nothing on screen: the key zooms");
    assert!(
        !typing_in(&[
            Widget::Editor { focused: false },
            Widget::Field { focused: false },
            Widget::Button { focused: true },
        ]),
        "a focused button, such as the zoom bar's own +, leaves the key to zoom"
    );
}

fn tile(zoom: ShareZoom) -> ZoomableTile {
    let mut frames = VideoFrames::default();
    let picture = VideoPicture::Rgba(VideoFrame {
        width: 160,
        height: 90,
        data: vec![0; 160 * 90 * 4],
        timestamp_us: 0,
    });
    show(&mut frames, &screen(), picture).expect("a 160x90 RGBA picture is valid");
    let picture = frames.picture(&screen()).expect("the picture is kept");
    ZoomableTile::new(
        VideoTile::new(screen(), Arc::clone(picture), GpuSlot::default()),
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

const ONE_NOTCH: mouse::ScrollDelta = mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };

const fn wheel_by(delta: mouse::ScrollDelta) -> Event {
    Event::Mouse(mouse::Event::WheelScrolled { delta })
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
    wheeled_by(zoom, held, cursor, ONE_NOTCH)
}

fn wheeled_by(
    zoom: ShareZoom,
    held: keyboard::Modifiers,
    cursor: mouse::Cursor,
    delta: mouse::ScrollDelta,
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
        .update(&mut state, &wheel_by(delta), BOUNDS, cursor)?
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

/// The notches the tile reads from a ctrl wheel move of `delta`.
fn notches_of(delta: mouse::ScrollDelta) -> f32 {
    let (message, _) = wheeled_by(
        ShareZoom::FIT,
        keyboard::Modifiers::CTRL,
        over(40.0, 45.0),
        delta,
    )
    .expect("the wheel zooms");
    match message {
        StageMsg::Zoom(_, ZoomMsg::Wheel { notches, .. }) => Some(notches),
        _ => None,
    }
    .expect("a ctrl wheel over the tile sends a wheel zoom")
}

#[test]
fn a_wheel_move_counts_its_notches_in_lines_or_pixels() {
    let lines = notches_of(mouse::ScrollDelta::Lines { x: 0.0, y: 3.0 });
    assert!((lines - 3.0).abs() < 1e-6, "three lines: {lines}");
    // A touchpad reports pixels; 40 of them make one notch.
    let pixels = notches_of(mouse::ScrollDelta::Pixels { x: 0.0, y: 80.0 });
    assert!((pixels - 2.0).abs() < 1e-6, "80 pixels: {pixels}");
}

#[test]
fn a_tile_or_picture_with_no_size_puts_the_pointer_in_the_middle() {
    let flat_tile = photon_iced::share_zoom::point_on_picture(
        iced::Point::new(10.0, 10.0),
        Size::new(0.0, 100.0),
        [1.0, 1.0],
    );
    assert!((flat_tile.x - 0.5).abs() < 1e-6, "{flat_tile:?}");
    let flat_picture = photon_iced::share_zoom::point_on_picture(
        iced::Point::new(10.0, 10.0),
        Size::new(100.0, 100.0),
        [0.0, 1.0],
    );
    assert!((flat_picture.x - 0.5).abs() < 1e-6, "{flat_picture:?}");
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
        me: false,
        user: UserId::new(format!("@{name}:example.org")),
        speaking: false,
        microphone_muted: false,
        deafened: false,
        music: false,
        connection: photon_api::calls::LinkQuality::Fine,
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

fn calling(names: &[&str]) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: names.iter().map(|name| person(name)).collect::<Arc<[_]>>(),
        ..CallVm::default()
    });
    area
}

fn show_picture(area: &mut CallArea, on: &FrameTarget) {
    let picture = VideoPicture::Rgba(VideoFrame {
        width: 16,
        height: 9,
        data: vec![0; 16 * 9 * 4],
        timestamp_us: 0,
    });
    show(area.frames(), on, picture).expect("a 16x9 RGBA picture is valid");
}

#[test]
fn a_zoom_key_in_the_call_area_zooms_the_watched_screen() {
    let mut area = calling(&["alice"]);
    show_picture(&mut area, &screen());
    let zoomed = ZoomMsg::In.apply(&ShareZoom::FIT).percent_label();
    assert_ne!(zoomed, ShareZoom::FIT.percent_label());
    assert!(
        simulator(area.view(&photon_iced::tile_chrome::Faces::default()))
            .find(ShareZoom::FIT.percent_label())
            .is_ok()
    );

    area.zoom_key(ZoomMsg::In);
    assert!(
        simulator(area.view(&photon_iced::tile_chrome::Faces::default()))
            .find(zoomed.clone())
            .is_ok(),
        "the bar does not read {zoomed} after a zoom key"
    );
}

/// The targets a ctrl wheel zooms anywhere over the call area.
fn wheel_zooms(area: &CallArea) -> Vec<FrameTarget> {
    let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    for y in (0..48_u16).map(|row| f32::from(row) * 16.0) {
        for x in (0..32_u16).map(|column| f32::from(column) * 32.0) {
            ui.point_at(iced::Point::new(x, y));
            ui.simulate([
                Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL)),
                wheel_by(ONE_NOTCH),
            ]);
        }
    }
    ui.into_messages()
        .filter_map(|message| match message {
            Message::Stage(StageMsg::Zoom(target, ZoomMsg::Wheel { .. })) => Some(target),
            _ => None,
        })
        .collect()
}

#[test]
fn the_wheel_zooms_a_screen_tile_and_never_a_camera() {
    let camera = target("bob", VideoTrack::Camera);
    let mut area = calling(&["alice", "bob"]);
    show_picture(&mut area, &screen());
    show_picture(&mut area, &camera);
    let zoomed = wheel_zooms(&area);
    assert!(
        zoomed.contains(&screen()),
        "no ctrl wheel over the call area zoomed the screen"
    );
    assert!(
        !zoomed.contains(&camera),
        "a ctrl wheel zoomed a camera: {zoomed:?}"
    );
}
