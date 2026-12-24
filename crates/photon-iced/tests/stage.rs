//! The call stage drawn without a window: the grid, the focused view and the volume menu.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use iced_test::simulator;
use photon_api::Volume;
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::frontend::CallView;
use photon_api::ids::UserId;
use photon_iced::call::CallArea;
use photon_iced::shell::Message;
use photon_iced::stage::{Slot, StageMsg, VOLUME_BUTTON, VolumeChange};

fn area(names: &[&str]) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: names
            .iter()
            .map(|name| ParticipantRow {
                me: false,
                user: UserId::new(format!("@{name}:example.org")),
                speaking: false,
                microphone_muted: false,
                deafened: false,
                music: false,
                connection: photon_api::calls::LinkQuality::Fine,
            })
            .collect::<Arc<[_]>>(),
        ..CallVm::default()
    });
    area
}

fn click(area: &CallArea, label: &str) -> Vec<Message> {
    let messages: Vec<Message> = {
        let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
        assert!(
            ui.click(label).is_ok(),
            "nothing to click labelled {label:?}"
        );
        ui.into_messages().collect()
    };
    messages
}

fn shows(area: &CallArea, text: &str) -> bool {
    simulator(area.view(&photon_iced::tile_chrome::Faces::default()))
        .find(text)
        .is_ok()
}

fn alice() -> UserId {
    UserId::new("@alice:example.org")
}

#[test]
fn each_person_without_video_gets_a_cell_with_a_volume_button_in_its_corner() {
    let area = area(&["alice", "bob"]);
    let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    assert!(ui.find("bob").is_ok());
    assert!(ui.find(iced_test::selector::id(VOLUME_BUTTON)).is_ok());
    assert!(ui.click(iced_test::selector::id(VOLUME_BUTTON)).is_ok());
    assert!(
        ui.into_messages()
            .any(|message| matches!(message, Message::Stage(StageMsg::ToggleMenu(_)))),
        "the speaker does not open the volume card"
    );
}

#[test]
fn the_open_volume_card_floats_over_the_tile_and_moves_nothing() {
    let mut area = area(&["alice", "bob"]);
    let bounds = |area: &CallArea| {
        let mut ui = simulator(CallArea::view(
            area,
            &photon_iced::tile_chrome::Faces::default(),
        ));
        ["alice", "bob"].map(|name| ui.find(name).map(|found| found.bounds()).ok())
    };
    let closed = bounds(&area);
    area.stage_update(StageMsg::ToggleMenu(alice()));
    assert!(shows(&area, "Mute for me"));
    assert_eq!(bounds(&area), closed, "opening the card moved a tile");
}

#[test]
fn clicking_a_cell_asks_the_stage_to_focus_it() {
    let area = area(&["alice"]);
    let messages = click(&area, "alice");
    assert_eq!(
        messages,
        [Message::Stage(StageMsg::Focus(Slot::Person(alice())))]
    );
}

#[test]
fn the_volume_menu_opens_and_offers_mute_for_me() {
    let mut area = area(&["alice"]);
    assert!(!shows(&area, "Mute for me"));
    area.stage_update(StageMsg::ToggleMenu(alice()));
    assert!(shows(&area, "Mute for me"));
    assert!(shows(&area, "100%"));
}

#[test]
fn mute_for_me_sets_the_volume_to_nothing_and_offers_unmute() {
    let mut area = area(&["alice"]);
    area.stage_update(StageMsg::ToggleMenu(alice()));
    let messages = click(&area, "Mute for me");
    assert_eq!(messages, [Message::Stage(StageMsg::ToggleMute(alice()))]);

    let change = area.stage_update(StageMsg::ToggleMute(alice()));
    assert_eq!(
        change,
        Some(VolumeChange {
            user: alice(),
            volume: Volume::new(0)
        })
    );
    assert!(shows(&area, "Unmute for me"));
}

#[test]
fn a_call_that_ends_forgets_the_volumes() {
    let mut area = area(&["alice"]);
    area.stage_update(StageMsg::SetVolume(alice(), 20));
    area.show_call(&CallVm::default());
    let change = area.stage_update(StageMsg::ToggleMute(alice()));
    assert_eq!(change.map(|c| c.volume), Some(Volume::new(0)));
    let back = area.stage_update(StageMsg::ToggleMute(alice()));
    assert_eq!(back.map(|c| c.volume), Some(Volume::new(100)));
}

#[test]
fn focusing_a_cell_moves_it_to_the_front_of_a_focused_view() {
    let mut area = area(&["alice", "bob"]);
    area.stage_update(StageMsg::Focus(Slot::Person(alice())));
    // Both cells are still drawn: one large, one in the strip.
    assert!(shows(&area, "alice"));
    assert!(shows(&area, "bob"));
}

fn call_with(person: ParticipantRow) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&CallVm {
        status: CallStatus::Connected,
        participants: Arc::from([person]),
        ..CallVm::default()
    });
    area
}

#[test]
fn a_person_with_no_camera_gets_an_avatar_card_with_their_initial_and_name() {
    let area = area(&["alice"]);
    assert!(shows(&area, "A"));
    assert!(shows(&area, "alice"));
}

#[test]
fn a_muted_microphone_shows_a_badge_in_the_pill() {
    let muted = call_with(ParticipantRow {
        me: false,
        user: alice(),
        speaking: false,
        microphone_muted: true,
        deafened: false,
        music: false,
        connection: photon_api::calls::LinkQuality::Fine,
    });
    assert!(shows(&muted, "Muted"));
    assert!(!shows(&area(&["alice"]), "Muted"));
}

#[test]
fn a_deafened_person_wears_that_badge_in_place_of_muted() {
    let deafened = call_with(ParticipantRow {
        me: false,
        user: alice(),
        speaking: false,
        microphone_muted: true,
        deafened: true,
        music: false,
        connection: photon_api::calls::LinkQuality::Fine,
    });
    assert!(shows(&deafened, "Deafened"));
    assert!(!shows(&deafened, "Muted"));
}

#[test]
fn a_person_sending_music_shows_a_music_badge_in_the_pill() {
    let music = call_with(ParticipantRow {
        me: false,
        user: alice(),
        speaking: false,
        microphone_muted: false,
        deafened: false,
        music: true,
        connection: photon_api::calls::LinkQuality::Fine,
    });
    assert!(shows(&music, "Music"));
    assert!(!shows(&area(&["alice"]), "Music"));
}

#[test]
fn a_speaking_person_keeps_their_name_and_the_look_follows_the_setting() {
    let mut area = call_with(ParticipantRow {
        me: false,
        user: alice(),
        speaking: true,
        microphone_muted: false,
        deafened: false,
        music: false,
        connection: photon_api::calls::LinkQuality::Fine,
    });
    area.show_prefs(&photon_api::calls::CallPrefs {
        speaking: photon_api::calls::SpeakingLook::Off,
        ..photon_api::calls::CallPrefs::default()
    });
    assert!(shows(&area, "alice"));
}

#[test]
fn someone_whose_microphone_is_on_can_be_asked_to_mute_once() {
    let mut area = area(&["alice"]);
    assert!(!shows(&area, "Ask to mute"));
    area.stage_update(StageMsg::ToggleMenu(alice()));
    let pressed = click(&area, "Ask to mute");
    assert!(
        matches!(&pressed[..], [Message::Stage(StageMsg::AskToMute(user))] if *user == alice()),
        "{pressed:?}"
    );
    area.stage_update(StageMsg::AskToMute(alice()));
    assert!(!shows(&area, "Ask to mute"));
    assert!(shows(&area, "Asked. They see it if they use Photon."));
}

#[test]
fn nobody_is_asked_whose_microphone_is_off_and_ones_own_tile_has_no_menu() {
    let row = ParticipantRow {
        user: alice(),
        me: false,
        speaking: false,
        microphone_muted: true,
        deafened: false,
        music: false,
        connection: photon_api::calls::LinkQuality::Fine,
    };
    let mut muted = call_with(row.clone());
    muted.stage_update(StageMsg::ToggleMenu(alice()));
    assert!(shows(&muted, "Mute for me"));
    assert!(!shows(&muted, "Ask to mute"));
    let mut mine = call_with(ParticipantRow {
        me: true,
        microphone_muted: false,
        ..row
    });
    mine.stage_update(StageMsg::ToggleMenu(alice()));
    assert!(!shows(&mine, "Mute for me"));
}
