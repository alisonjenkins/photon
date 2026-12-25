//! Full screen for a watched screen: the button, F11 and Escape, what the full screen window
//! shows, and when it ends. No window is opened; the tasks that would change one are counted.

#![allow(clippy::expect_used)]

use std::time::{Duration, Instant};

use photon_types::{VideoFrame, VideoPicture};
use iced::keyboard::{self, Key, key::Named};
use iced::{Event, event::Status, mouse, window};
use iced_test::simulator;
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::frames::{FrameSink, FrameTarget, VideoTrack};
use photon_api::frontend::CallView;
use photon_api::ids::{DeviceId, UserId};
use photon_core::call::frames::show;
use photon_iced::call::CallArea;
use photon_iced::shell::{Message, input_event, window_key};
use photon_iced::stage::StageMsg;

fn user(name: &str) -> UserId {
    UserId::new(format!("@{name}:example.org"))
}

fn screen_of(name: &str) -> FrameTarget {
    FrameTarget {
        user: user(name),
        device: DeviceId::new("DEVICE"),
        track: VideoTrack::Screen,
    }
}

fn screen() -> FrameTarget {
    screen_of("alice")
}

/// A call with a screen from each of `names`, and the main window open.
fn area(names: &[&str]) -> (CallArea, window::Id) {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: names
            .iter()
            .map(|name| ParticipantRow {
                me: false,
                user: user(name),
                speaking: false,
                microphone_muted: false,
                deafened: false,
                music: false,
                connection: photon_api::calls::LinkQuality::Fine,
            })
            .collect::<Vec<_>>()
            .into(),
        ..CallVm::default()
    });
    for name in names {
        let picture = VideoPicture::Rgba(VideoFrame {
            width: 16,
            height: 9,
            data: vec![0; 16 * 9 * 4],
            timestamp_us: 0,
        });
        show(area.frames(), &screen_of(name), picture).expect("a valid picture");
    }
    let main = window::Id::unique();
    area.set_main_window(main);
    (area, main)
}

fn shows(view: iced::Element<'_, Message>, text: &str) -> bool {
    simulator(view).find(text).is_ok()
}

fn pressed(named: Named) -> Event {
    let key = Key::Named(named);
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    })
}

#[test]
fn the_button_fills_the_main_window_with_the_screen() {
    let (mut area, main) = area(&["alice"]);
    assert!(area.window_view(main).is_none(), "windowed shows the shell");

    assert!(area.fullscreen(&screen()).units() > 0);

    let view = area.window_view(main).expect("the screen fills the window");
    assert!(shows(view, "Exit full screen"));
    let view = area.window_view(main).expect("the screen fills the window");
    assert!(!shows(view, "Bring back"), "the main window is no pop-out");
}

#[test]
fn full_screen_needs_a_picture_of_a_screen_and_an_open_main_window() {
    let (mut area, _) = area(&["alice"]);
    assert_eq!(area.fullscreen(&screen_of("bob")).units(), 0);

    let mut closed = CallArea::default();
    assert_eq!(closed.fullscreen(&screen()).units(), 0);
}

#[test]
fn the_stage_offers_full_screen_for_a_screen_and_the_button_says_so() {
    let (area, _) = area(&["alice"]);
    let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    assert!(ui.click("Full screen").is_ok());
    let messages: Vec<Message> = ui.into_messages().collect();
    assert_eq!(messages, [Message::Stage(StageMsg::Fullscreen(screen()))]);
}

#[test]
fn a_pop_out_goes_full_screen_in_its_own_window_not_the_main_one() {
    let (mut area, main) = area(&["alice"]);
    let _ = area.pop_out(&screen());
    let popped = area.windows().id_of(&screen()).expect("a window");

    assert!(area.fullscreen(&screen()).units() > 0);

    assert!(area.windows().is_fullscreen(popped));
    assert!(!area.windows().is_fullscreen(main));
    let view = area.window_view(popped).expect("the pop-out's view");
    assert!(shows(view, "Exit full screen"));
    let view = area.window_view(popped).expect("the pop-out's view");
    assert!(shows(view, "Bring back"));
}

#[test]
fn f11_acts_on_the_only_screen_but_not_on_several() {
    let (mut one, main) = area(&["alice"]);
    assert!(one.fullscreen_key(main).units() > 0);
    assert!(one.windows().is_fullscreen(main));
    assert!(one.fullscreen_key(main).units() > 0, "F11 again leaves");
    assert!(!one.windows().is_fullscreen(main));

    let (mut two, main) = area(&["alice", "bob"]);
    assert_eq!(two.fullscreen_key(main).units(), 0, "which screen?");
}

#[test]
fn f11_in_a_pop_out_toggles_that_window() {
    let (mut area, _) = area(&["alice", "bob"]);
    let _ = area.pop_out(&screen());
    let popped = area.windows().id_of(&screen()).expect("a window");

    assert!(area.fullscreen_key(popped).units() > 0);
    assert!(area.windows().is_fullscreen(popped));
}

#[test]
fn escape_leaves_full_screen_and_is_then_spent() {
    let (mut area, main) = area(&["alice"]);
    let _ = area.fullscreen(&screen());

    let left = area.escape(main).expect("Escape was for the full screen");
    assert!(left.units() > 0);
    assert!(!area.windows().is_fullscreen(main));
    assert!(area.escape(main).is_none(), "now it is any other Escape");
}

#[test]
fn escape_in_a_pop_out_never_reaches_the_main_window() {
    let (mut area, _) = area(&["alice"]);
    let _ = area.pop_out(&screen());
    let popped = area.windows().id_of(&screen()).expect("a window");

    assert_eq!(area.escape(popped).expect("spent there").units(), 0);
}

#[test]
fn popping_out_the_screen_that_fills_the_main_window_leaves_full_screen() {
    let (mut area, main) = area(&["alice"]);
    let _ = area.fullscreen(&screen());

    assert!(area.pop_out(&screen()).units() > 0);

    assert!(!area.windows().is_fullscreen(main));
    assert!(area.window_view(main).is_none());
}

#[test]
fn full_screen_ends_with_the_share_and_with_the_call() {
    let (mut area, main) = area(&["alice", "bob"]);
    let _ = area.fullscreen(&screen());
    area.frames().clear(&screen());
    assert!(area.close_dead_windows().units() > 0);
    assert!(!area.windows().is_fullscreen(main));

    let _ = area.fullscreen(&screen_of("bob"));
    area.show_call(&CallVm::default());
    assert!(area.close_dead_windows().units() > 0);
    assert!(!area.windows().is_fullscreen(main));
}

#[test]
fn the_controls_hide_once_the_mouse_rests_and_come_back_with_input() {
    let (mut area, main) = area(&["alice"]);
    let _ = area.fullscreen(&screen());
    let view = area.window_view(main).expect("full screen");
    assert!(shows(view, "Fit"));

    area.tick(Instant::now() + Duration::from_secs(30));
    let view = area.window_view(main).expect("full screen");
    assert!(!shows(view, "Fit"), "the bar hides while the mouse rests");

    area.input(main, Instant::now() + Duration::from_secs(31));
    let view = area.window_view(main).expect("full screen");
    assert!(shows(view, "Fit"));
}

#[test]
fn f11_and_escape_come_from_the_window_they_were_pressed_in() {
    let id = window::Id::unique();
    assert_eq!(
        window_key(pressed(Named::F11), Status::Ignored, id),
        Some(Message::Fullscreen(id))
    );
    assert_eq!(
        window_key(pressed(Named::Escape), Status::Ignored, id),
        Some(Message::Escape(id))
    );
    assert_eq!(window_key(pressed(Named::Enter), Status::Ignored, id), None);
    assert_eq!(window_key(pressed(Named::F11), Status::Captured, id), None);
}

#[test]
fn pointer_and_key_input_is_told_with_its_window() {
    let id = window::Id::unique();
    let moved = Event::Mouse(mouse::Event::CursorMoved {
        position: iced::Point::ORIGIN,
    });
    assert!(matches!(
        input_event(moved, Status::Ignored, id),
        Some(Message::Input(window, _)) if window == id
    ));
    assert!(input_event(pressed(Named::Enter), Status::Captured, id).is_some());
    assert!(input_event(Event::Mouse(mouse::Event::CursorLeft), Status::Ignored, id).is_none());
}
