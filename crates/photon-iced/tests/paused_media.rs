//! A person's tile says when a stream of theirs is paused, and offers to try it again.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use iced_test::simulator;
use photon_api::calls::CallStatus;
use photon_api::calls::CallVm;
use photon_api::calls::LinkQuality;
use photon_api::calls::ParticipantRow;
use photon_api::calls::PausedVm;
use photon_api::calls::UnsupportedTrack;
use photon_api::frontend::CallView;
use photon_api::ids::UserId;
use photon_iced::call::CallArea;
use photon_iced::shell::Message;
use photon_iced::stage::RETRY_PAUSED;
use photon_iced::stage::StageMsg;
use photon_iced::tile_chrome::Faces;

const NOTICE: &str = "Paused: this camera kept crashing the decoder";

fn bob() -> UserId {
    UserId::new("@bob:example.org")
}

fn area(paused: &[bool]) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: Arc::from([ParticipantRow {
            user: bob(),
            me: false,
            speaking: false,
            microphone_muted: false,
            deafened: false,
            music: false,
            connection: LinkQuality::Fine,
        }]),
        paused: paused
            .iter()
            .map(|&can_retry| PausedVm {
                user: bob(),
                track: UnsupportedTrack::Camera,
                notice: Arc::from(NOTICE),
                can_retry,
            })
            .collect(),
        ..CallVm::default()
    });
    area
}

fn shows(area: &CallArea, text: &str) -> bool {
    simulator(area.view(&Faces::default())).find(text).is_ok()
}

#[test]
fn a_paused_camera_is_said_on_the_tile_and_retry_asks_for_it() {
    let area = area(&[true]);
    assert!(shows(&area, NOTICE));
    let mut ui = simulator(area.view(&Faces::default()));
    ui.click(RETRY_PAUSED).expect("the tile offers a retry");
    let messages: Vec<Message> = ui.into_messages().collect();
    assert_eq!(
        messages,
        [Message::Stage(StageMsg::RetryPaused(
            bob(),
            UnsupportedTrack::Camera
        ))]
    );
}

#[test]
fn a_stream_that_cannot_be_retried_offers_no_retry() {
    let area = area(&[false]);
    assert!(shows(&area, NOTICE));
    assert!(!shows(&area, RETRY_PAUSED));
}

#[test]
fn nothing_is_said_when_nothing_is_paused() {
    assert!(!shows(&area(&[]), RETRY_PAUSED));
}
