//! The small window with the whole call in it: who it shows, its controls, and when it opens
//! and goes. No window is opened; the tasks that would open one are only counted.

#![allow(clippy::expect_used)]

mod support;

use iced::window;
use iced_test::simulator;
use photon_api::calls::{CallStatus, CallVm, LinkQuality, ParticipantRow};
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::frontend::CallView;
use photon_api::ids::{DeviceId, UserId};
use photon_api::keymap::KeymapVm;
use photon_core::call::frames::show;
use photon_iced::call::CallArea;
use photon_iced::call_bar::CallBarMsg;
use photon_iced::call_window::{CLOSE, OPEN, TITLE};
use photon_iced::menu::{Menu, MenuMsg};
use photon_iced::shell::Message;
use photon_iced::stage::{Slot, StageMsg};
use photon_iced::tile_chrome::Faces;
use photon_types::{VideoFrame, VideoPicture};
use support::named_button;

fn user(name: &str) -> UserId {
    UserId::new(format!("@{name}:example.org"))
}

fn target(name: &str, track: VideoTrack) -> FrameTarget {
    FrameTarget {
        user: user(name),
        device: DeviceId::new("DEVICE"),
        track,
    }
}

fn person(name: &str, speaking: bool) -> ParticipantRow {
    ParticipantRow {
        user: user(name),
        speaking,
        microphone_muted: false,
        deafened: false,
        me: false,
        music: false,
        connection: LinkQuality::Fine,
    }
}

fn call(people: &[ParticipantRow]) -> CallVm {
    CallVm {
        status: CallStatus::Connected,
        participants: people.into(),
        own_camera: Some(target("me", VideoTrack::Camera)),
        ..CallVm::default()
    }
}

fn area(people: &[ParticipantRow], pictures: &[FrameTarget]) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&call(people));
    for target in pictures {
        let picture = VideoPicture::Rgba(VideoFrame {
            width: 16,
            height: 9,
            data: vec![0; 16 * 9 * 4],
            timestamp_us: 0,
        });
        show(area.frames(), target, picture).expect("a valid picture");
    }
    area
}

fn small_shows(area: &CallArea, text: &str) -> bool {
    let window = area.small_view(&Faces::default(), None, &KeymapVm::default());
    simulator(window).find(text).is_ok()
}

/// What a press on the line of the call's menu sends.
fn picked() -> Message {
    Message::Menu(MenuMsg::Pick(Box::new(Message::Stage(StageMsg::CallWindow))))
}

fn main_presses(area: &CallArea, text: &str) -> Vec<Message> {
    let menu = Some(Menu::Call);
    let mut ui = simulator(area.view_waiting(&Faces::default(), None, menu));
    assert!(ui.click(text).is_ok(), "no {text}");
    ui.into_messages().collect()
}

#[test]
fn it_opens_from_beside_the_status_once_and_closes_from_there() {
    let mut area = area(&[person("alice", false)], &[]);
    assert_eq!(main_presses(&area, OPEN), [picked()]);

    assert!(area.toggle_call_window().units() > 0);
    assert!(area.windows().call().is_some());
    assert_eq!(main_presses(&area, CLOSE), [picked()]);

    assert!(area.toggle_call_window().units() > 0);
    assert_eq!(area.windows().call(), None);
}

#[test]
fn there_is_none_out_of_a_call_and_it_goes_with_the_call() {
    let mut area = area(&[person("alice", false)], &[]);
    let _ = area.toggle_call_window();
    assert_eq!(area.close_dead_windows().units(), 0, "the call is up");
    area.show_call(&CallVm::default());
    assert!(area.close_dead_windows().units() > 0);
    assert_eq!(area.windows().call(), None);

    assert_eq!(area.toggle_call_window().units(), 0);
    assert_eq!(area.windows().call(), None);
    assert!(simulator(area.view_waiting(&Faces::default(), None, Some(Menu::Call))).find(OPEN).is_err());
}

#[test]
fn closing_it_closes_only_it_and_escape_in_it_is_spent() {
    let mut area = area(&[person("alice", false)], &[]);
    let _ = area.toggle_call_window();
    let id = area.windows().call().expect("the window is open");
    assert_eq!(area.window_title(id).as_deref(), Some(TITLE));
    assert!(area.escape(id).is_some());
    assert!(area.close_requested(window::Id::unique()).is_none(), "the main window");
    assert!(area.close_requested(id).is_some());
    assert_eq!(area.windows().call(), None);

    let _ = area.toggle_call_window();
    let id = area.windows().call().expect("the window is open");
    area.window_closed(id);
    assert_eq!(area.windows().call(), None, "closed by the system");
}

#[test]
fn it_opens_at_one_size_and_is_freed_once_when_it_has_the_focus() {
    let settings = photon_iced::call_window::settings();
    assert_eq!(settings.min_size, Some(settings.size));
    assert_eq!(settings.max_size, Some(settings.size));

    let mut area = area(&[person("alice", false)], &[]);
    let _ = area.toggle_call_window();
    let id = area.windows().call().expect("the window is open");
    assert_eq!(area.free_call_window(window::Id::unique()).units(), 0);
    assert!(area.windows().call_held());
    assert!(area.free_call_window(id).units() > 0);
    assert!(!area.windows().call_held());
    assert_eq!(area.free_call_window(id).units(), 0);
}

#[test]
fn it_shows_whoever_speaks_and_keeps_them_while_nobody_does() {
    let mut area = area(&[person("alice", false), person("bob", true)], &[]);
    assert!(small_shows(&area, "bob") && !small_shows(&area, "alice"));
    area.show_call(&call(&[person("alice", false), person("bob", false)]));
    assert!(small_shows(&area, "bob"));
    area.show_call(&call(&[person("alice", true), person("bob", false)]));
    assert!(small_shows(&area, "alice") && !small_shows(&area, "bob"));
}

#[test]
fn a_shared_screen_comes_before_the_speaker_and_the_users_pick_before_both() {
    let screen = target("alice", VideoTrack::Screen);
    let mut area = area(
        &[person("alice", false), person("bob", true)],
        std::slice::from_ref(&screen),
    );
    assert!(!small_shows(&area, "bob"), "the screen is shown");
    let _ = area.stage_update(StageMsg::Focus(Slot::Person(user("bob"))));
    assert!(small_shows(&area, "bob"));
    let _ = area.stage_update(StageMsg::Focus(Slot::Person(user("bob"))));
    let _ = area.pop_out(&screen);
    assert!(small_shows(&area, "bob"), "the screen has a window of its own");
}

#[test]
fn the_own_camera_shows_only_while_nobody_else_is_there() {
    let me = target("me", VideoTrack::Camera);
    let mut area = area(&[], std::slice::from_ref(&me));
    assert!(small_shows(&area, "me"));
    area.show_call(&call(&[person("alice", false)]));
    assert!(small_shows(&area, "alice") && !small_shows(&area, "me"));
}

#[test]
fn its_controls_are_the_bars_and_a_lost_call_says_so() {
    let mut area = area(&[person("alice", false)], &[]);
    for (words, message) in [
        ("Mic", CallBarMsg::ToggleMicrophone),
        ("Camera off", CallBarMsg::ToggleCamera),
        ("Leave", CallBarMsg::Leave),
    ] {
        let window = area.small_view(&Faces::default(), None, &KeymapVm::default());
        let button = named_button(window, words).expect("each control has its name");
        let window = area.small_view(&Faces::default(), None, &KeymapVm::default());
        let mut ui = simulator(window);
        ui.point_at(button);
        ui.simulate(iced_test::simulator::click());
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), [Message::CallBar(message)]);
    }
    area.show_call(&CallVm {
        status: CallStatus::Joining,
        ..call(&[])
    });
    assert!(small_shows(&area, "Joining the call…") && !small_shows(&area, "Leave"));
}
