//! Popping a watched screen out into a window of its own: which windows the call area asks
//! for, what the stage and the window show, and when a window goes. No window is opened; the
//! tasks that would open one are only counted.

#![allow(clippy::expect_used)]

use photon_types::{VideoFrame, VideoPicture};
use iced::window;
use iced_test::simulator;
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::frames::{FrameSink, FrameTarget, VideoTrack};
use photon_api::frontend::CallView;
use photon_api::ids::{DeviceId, UserId};
use photon_core::call::frames::show;
use photon_iced::call::CallArea;
use photon_iced::shell::Message;
use photon_iced::stage::{Slot, Stage, StageMsg};

fn alice() -> UserId {
    UserId::new("@alice:example.org")
}

fn target(track: VideoTrack) -> FrameTarget {
    FrameTarget {
        user: alice(),
        device: DeviceId::new("DEVICE"),
        track,
    }
}

fn screen() -> FrameTarget {
    target(VideoTrack::Screen)
}

/// A call with alice in it, and a picture of her on `tracks`.
fn area(tracks: &[VideoTrack]) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: vec![ParticipantRow {
            me: false,
            user: alice(),
            speaking: false,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: photon_api::calls::LinkQuality::Fine,
        }]
        .into(),
        ..CallVm::default()
    });
    for track in tracks {
        let picture = VideoPicture::Rgba(VideoFrame {
            width: 16,
            height: 9,
            data: vec![0; 16 * 9 * 4],
            timestamp_us: 0,
        });
        show(area.frames(), &target(*track), picture).expect("a valid picture");
    }
    area
}

fn shows(area: &CallArea, text: &str) -> bool {
    simulator(area.view(&photon_iced::tile_chrome::Faces::default()))
        .find(text)
        .is_ok()
}

fn id_of(area: &CallArea) -> window::Id {
    area.windows()
        .id_of(&screen())
        .expect("the screen has a window")
}

#[test]
fn popping_out_a_screen_opens_one_window_for_it() {
    let mut area = area(&[VideoTrack::Screen]);

    assert!(area.pop_out(&screen()).units() > 0);
    assert!(area.windows().is_popped(&screen()));
    assert_eq!(area.pop_out(&screen()).units(), 0, "a second window");
}

#[test]
fn only_a_screen_with_a_picture_is_popped_out() {
    let mut area = area(&[VideoTrack::Camera]);

    assert_eq!(area.pop_out(&screen()).units(), 0, "a screen nobody shares");
    assert_eq!(area.pop_out(&target(VideoTrack::Camera)).units(), 0);
    assert!(!area.windows().is_popped(&screen()));
}

#[test]
fn the_stage_offers_pop_out_and_then_a_placeholder_with_bring_back() {
    let mut area = area(&[VideoTrack::Screen]);
    assert!(shows(&area, "Pop out"));
    assert!(!shows(&area, "Popped out into its own window"));

    let _ = area.pop_out(&screen());

    assert!(shows(&area, "Popped out into its own window"));
    assert!(shows(&area, "Bring back"));
    assert!(!shows(&area, "Pop out"));
}

#[test]
fn the_buttons_send_their_messages() {
    let area_with = area(&[VideoTrack::Screen]);
    let mut ui = simulator(area_with.view(&photon_iced::tile_chrome::Faces::default()));
    assert!(ui.click("Pop out").is_ok());
    let messages: Vec<Message> = ui.into_messages().collect();
    assert_eq!(messages, [Message::Stage(StageMsg::PopOut(screen()))]);
}

#[test]
fn the_window_shows_the_screen_with_its_zoom_bar_and_bring_back() {
    let mut area = area(&[VideoTrack::Screen]);
    let _ = area.pop_out(&screen());
    let id = id_of(&area);

    let window = area.window_view(id).expect("a pop-out has a view");
    let mut ui = simulator(window);
    assert!(ui.find("Bring back").is_ok());
    assert!(ui.find("Fit").is_ok());
    assert!(area.window_view(window::Id::unique()).is_none());
}

#[test]
fn the_window_is_named_for_the_sharer() {
    let mut area = area(&[VideoTrack::Screen]);
    let _ = area.pop_out(&screen());

    assert_eq!(
        area.window_title(id_of(&area)).as_deref(),
        Some("alice's screen \u{b7} Photon")
    );
}

#[test]
fn unpinning_lets_go_of_that_screen_only() {
    let mut stage = Stage::default();
    let slots = [Slot::Video(screen()), Slot::Person(alice())];
    stage.update(StageMsg::Focus(Slot::Video(screen())));
    assert_eq!(stage.shown_focus(&slots, &[]), Some(slots[0].clone()));

    stage.unpin(&slots[1]);
    assert_eq!(stage.shown_focus(&slots, &[]), Some(slots[0].clone()));
    stage.unpin(&slots[0]);
    assert_eq!(stage.shown_focus(&slots, &[]), None);
}

#[test]
fn bringing_a_screen_back_closes_its_window() {
    let mut area = area(&[VideoTrack::Screen]);
    let _ = area.pop_out(&screen());

    assert!(area.put_back(&screen()).units() > 0);
    assert!(!area.windows().is_popped(&screen()));
    assert!(shows(&area, "Pop out"));
    assert_eq!(area.put_back(&screen()).units(), 0);
}

#[test]
fn closing_the_window_puts_the_screen_back_and_the_main_window_is_not_one_of_them() {
    let mut area = area(&[VideoTrack::Screen]);
    let _ = area.pop_out(&screen());
    let id = id_of(&area);

    assert!(area.close_requested(window::Id::unique()).is_none());
    assert!(area.close_requested(id).is_some());
    assert!(!area.windows().is_popped(&screen()));
}

#[test]
fn a_window_the_system_closed_is_forgotten() {
    let mut area = area(&[VideoTrack::Screen]);
    let _ = area.pop_out(&screen());

    area.window_closed(id_of(&area));

    assert!(!area.windows().is_popped(&screen()));
}

#[test]
fn the_window_closes_when_the_share_ends() {
    let mut area = area(&[VideoTrack::Screen, VideoTrack::Camera]);
    let _ = area.pop_out(&screen());
    assert_eq!(area.close_dead_windows().units(), 0, "the share is live");

    area.frames().clear(&screen());

    assert!(area.close_dead_windows().units() > 0);
    assert!(!area.windows().is_popped(&screen()));
}

#[test]
fn the_window_closes_when_the_call_ends() {
    let mut area = area(&[VideoTrack::Screen]);
    let _ = area.pop_out(&screen());

    area.show_call(&CallVm::default());

    assert!(area.close_dead_windows().units() > 0);
    assert!(!area.windows().is_popped(&screen()));
}
