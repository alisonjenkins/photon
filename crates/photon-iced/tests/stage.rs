//! The call stage drawn without a window: the grid, the focused view and the volume menu.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use iced_test::simulator;
use photon_api::Volume;
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::connection::{Carries, ConnectionVm, MEASURING, TrackConnection};
use photon_api::frontend::CallView;
use photon_api::ids::UserId;
use photon_iced::call::CallArea;
use photon_iced::shell::Message;
use photon_api::call_reactions::CallReactionsVm;
use photon_api::frontend::CallReactionsView as _;
use photon_iced::stage_pages::{NEXT, PREVIOUS, SHOW_GRID, SHOW_SPEAKER};
use photon_iced::stage::{
    HEAR_FIRST, HIDE_REACTIONS, SHOW_REACTIONS, Slot, StageMsg, VOLUME_BUTTON, VolumeChange,
};

fn area(names: &[&str]) -> CallArea {
    let mut area = CallArea::default();
    area.show_call(&call(names));
    area
}

fn call(names: &[&str]) -> CallVm {
    CallVm {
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
    }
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
fn the_volume_card_of_a_small_tile_shows_whole() {
    let mut area = area(&[
        "alice", "bob", "carol", "dave", "erin", "frank", "grace", "heidi", "ivan", "judy",
        "karl", "liam",
    ]);
    area.stage_update(StageMsg::ToggleMenu(UserId::new("@liam:example.org")));
    let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    for label in ["Mute for me", HEAR_FIRST, HIDE_REACTIONS] {
        let found = ui.find(label).ok();
        let whole = found.as_ref().map(|found| found.bounds().size());
        let seen = found.and_then(|found| found.visible_bounds());
        let cut = whole.zip(seen).map(|(whole, seen)| {
            (whole.width - seen.width).max(whole.height - seen.height) > 0.1
        });
        assert_eq!(cut, Some(false), "{label} is missing or cut off");
    }
    assert!(ui.click(HIDE_REACTIONS).is_ok());
    assert!(
        ui.into_messages()
            .any(|message| matches!(message, Message::Stage(StageMsg::HideReactions(..)))),
        "the card's last button cannot be pressed"
    );
}

#[test]
fn the_volume_card_hides_a_persons_reactions_and_offers_them_back() {
    let mut area = area(&["alice"]);
    area.stage_update(StageMsg::ToggleMenu(alice()));
    assert_eq!(
        click(&area, HIDE_REACTIONS),
        [Message::Stage(StageMsg::HideReactions(alice(), true))]
    );
    area.show_call_reactions(&CallReactionsVm {
        hidden: std::iter::once(alice()).collect(),
        ..CallReactionsVm::default()
    });
    assert_eq!(
        click(&area, SHOW_REACTIONS),
        [Message::Stage(StageMsg::HideReactions(alice(), false))]
    );
}

#[test]
fn the_volume_card_puts_a_person_over_the_others_and_back() {
    let mut area = area(&["alice"]);
    area.stage_update(StageMsg::ToggleMenu(alice()));
    assert_eq!(
        click(&area, HEAR_FIRST),
        [Message::Stage(StageMsg::HearFirst(alice(), true))]
    );
    let first = CallVm {
        heard_first: [alice()].into(),
        ..call(&["alice"])
    };
    area.show_call(&first);
    assert_eq!(
        click(&area, HEAR_FIRST),
        [Message::Stage(StageMsg::HearFirst(alice(), false))]
    );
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
fn a_tile_says_why_its_person_has_no_picture_or_sound() {
    use photon_api::calls::{UnsupportedTrack, UnsupportedVm};

    let mut area = area(&["alice", "bob"]);
    let notice = |track, words: &str| UnsupportedVm {
        user: alice(),
        track,
        notice: Arc::from(words),
    };
    let mut call = CallVm {
        status: CallStatus::Connected,
        participants: [alice(), UserId::new("@bob:example.org")]
            .map(|user| ParticipantRow {
                user,
                speaking: false,
                microphone_muted: false,
                deafened: false,
                me: false,
                music: false,
                connection: photon_api::calls::LinkQuality::Fine,
            })
            .into(),
        ..CallVm::default()
    };
    call.unsupported = Arc::from([notice(UnsupportedTrack::Microphone, "No key yet")]);
    area.show_call(&call);
    assert!(shows(&area, "No key yet"));

    // Her share never showed a picture, so it has no tile of its own to say so.
    call.unsupported = Arc::from([notice(UnsupportedTrack::Screen, "Screen has no key")]);
    area.show_call(&call);
    assert!(shows(&area, "Screen has no key"));

    call.unsupported = Arc::from([]);
    area.show_call(&call);
    assert!(!shows(&area, "Screen has no key"));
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

/// Each person's place, to two decimals.
fn placed(slots: &[Slot]) -> Vec<(String, f32)> {
    photon_iced::stage::places(slots)
        .into_iter()
        .map(|(user, place)| (user.as_str().to_owned(), (place * 100.0).round() / 100.0))
        .collect()
}

#[test]
fn people_are_heard_from_their_place_in_the_grid() {
    let near = |area: &CallArea, wanted: &[f32]| {
        let places = area.places();
        places.len() == wanted.len()
            && places
                .iter()
                .zip(wanted)
                .all(|((_, place), wanted)| (place - wanted).abs() < 0.01)
    };
    assert!(near(&area(&[]), &[]));
    assert!(near(&area(&["alice"]), &[0.0]));
    assert!(near(&area(&["alice", "bob"]), &[-0.5, 0.5]));
    // Two rows: the second has one tile, which takes the whole width.
    assert!(near(&area(&["alice", "bob", "carol"]), &[-0.5, 0.5, 0.0]));
}

#[test]
fn a_person_with_a_camera_and_a_share_is_heard_from_their_face() {
    use photon_api::frames::{FrameTarget, VideoTrack};
    let video = |name: &str, track| {
        Slot::Video(FrameTarget {
            user: UserId::new(format!("@{name}:x")),
            device: photon_api::ids::DeviceId::new("D"),
            track,
        })
    };
    let slots = [video("a", VideoTrack::Screen), video("a", VideoTrack::Camera)];
    assert_eq!(placed(&slots), [("@a:x".to_owned(), 0.5)]);
    let slots = [video("a", VideoTrack::Screen), video("b", VideoTrack::Camera)];
    assert_eq!(
        placed(&slots),
        [("@b:x".to_owned(), 0.5), ("@a:x".to_owned(), -0.5)]
    );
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
fn the_open_card_says_how_its_person_reaches_this_device_and_nobody_elses() {
    let mut area = area(&["alice", "bob"]);
    let of = |name: &str| ConnectionVm {
        user: UserId::new(format!("@{name}:example.org")),
        own: false,
        unmeasured: false,
        tracks: vec![TrackConnection {
            carries: Carries::Voice,
            kbps: 32,
            fps: None,
            lost_percent: Some(0.4),
            jitter_ms: None,
        }],
        round_trip_ms: Some(24.0),
    };
    assert!(!shows(&area, MEASURING), "no card is open");

    area.stage_update(StageMsg::ToggleMenu(alice()));
    assert!(shows(&area, MEASURING));
    area.show_connection(Some(&of("bob")));
    assert!(shows(&area, MEASURING), "Bob's figures on Alice's card");
    area.show_connection(Some(&of("alice")));
    assert!(shows(&area, "Voice: 32 kb/s, 0.4% lost"));
    assert!(shows(&area, "Call server: 24 ms there and back"));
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
fn people_without_video_leave_the_stage_when_the_setting_says_so() {
    use photon_api::frames::{CpuPicture, FrameSink as _, FrameTarget, VideoTrack};

    let mut area = area(&["alice", "bob"]);
    let bobs = FrameTarget {
        user: UserId::new("@bob:example.org"),
        device: photon_api::ids::DeviceId::new("DEVICE"),
        track: VideoTrack::Camera,
    };
    let picture = CpuPicture::rgba(photon_types::VideoFrame {
        width: 2,
        height: 2,
        data: vec![0; 16],
        timestamp_us: 0,
    });
    area.frames().show_picture(&bobs, picture);
    assert!(shows(&area, "alice"));
    area.show_prefs(&photon_api::calls::CallPrefs {
        show_without_video: false,
        ..photon_api::calls::CallPrefs::default()
    });
    assert!(!shows(&area, "alice"));
    assert!(shows(&area, "bob"));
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

#[test]
fn a_tile_moves_past_the_one_beside_it_from_its_card() {
    use photon_iced::tile_order::{EARLIER, LATER};

    let mut area = area(&["alice", "bob"]);
    area.stage_update(StageMsg::ToggleMenu(alice()));
    assert!(!shows(&area, EARLIER), "the first tile has nobody before it");
    let pressed = click(&area, LATER);
    let moved = pressed.into_iter().find_map(|message| match message {
        Message::Stage(moved) => Some(moved),
        _ => None,
    });
    area.stage_update(moved.expect("the button moves the tile"));
    assert!(shows(&area, EARLIER) && !shows(&area, LATER));
}

/// Everybody in a call of `count`, named p100 and up so that no name is part of another.
fn crowd(count: usize) -> CallArea {
    let names: Vec<String> = (100..).take(count).map(|n| format!("p{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    area(&names)
}

fn shown(area: &CallArea, count: usize) -> Vec<usize> {
    let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    (0..count)
        .filter(|n| ui.find(format!("p{}", n.saturating_add(100)).as_str()).is_ok())
        .collect()
}

/// Presses `label` and does what it says.
fn press(area: &mut CallArea, label: &str) {
    for message in click(area, label) {
        if let Message::Stage(message) = message {
            let _ = area.stage_update(message);
        }
    }
}

#[test]
fn a_large_call_has_pages_with_everybody_on_one_of_them() {
    let mut area = crowd(60);
    press(&mut area, SHOW_GRID);
    assert!(area_lacks(&area, PREVIOUS));
    let first = shown(&area, 60);
    assert!(first.len() > 30 && first.len() < 60, "{first:?}");

    press(&mut area, NEXT);
    assert!(area_lacks(&area, NEXT));
    assert!(shows(&area, "Page 2 of 2"));
    let both = [first, shown(&area, 60)].concat();
    assert_eq!(both, (0..60).collect::<Vec<_>>());

    // They leave, and with them the second page.
    let names: Vec<String> = (100..103).map(|n| format!("p{n}")).collect();
    area.show_call(&call(&names.iter().map(String::as_str).collect::<Vec<_>>()));
    assert_eq!(shown(&area, 60), [0, 1, 2]);
    assert!(area_lacks(&area, PREVIOUS));
}

#[test]
fn a_large_call_shows_the_speaker_large_until_everybody_is_wanted() {
    let mut area = crowd(60);
    let mut call = area.vm().clone();
    call.participants = call
        .participants
        .iter()
        .cloned()
        .map(|mut person| {
            person.speaking = person.user.as_str().contains("p159");
            person
        })
        .collect();
    area.show_call(&call);
    assert!(shown(&area, 60).contains(&59), "the last of them is on the first page");

    press(&mut area, SHOW_GRID);
    assert!(!shown(&area, 60).contains(&59));
    press(&mut area, SHOW_SPEAKER);
    assert!(shown(&area, 60).contains(&59));
}

#[test]
fn a_small_call_has_no_pages() {
    let area = crowd(8);
    assert_eq!(shown(&area, 8).len(), 8);
    for label in [PREVIOUS, NEXT, SHOW_GRID, SHOW_SPEAKER] {
        assert!(area_lacks(&area, label), "{label}");
    }
}

/// Where the names of the first `count` people are in a stage of this size.
fn names_at(area: &CallArea, count: usize, size: (f32, f32)) -> Vec<iced::Point> {
    let view = area.view(&photon_iced::tile_chrome::Faces::default());
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), size, view);
    (100..)
        .take(count)
        .map(|n| ui.find(format!("p{n}").as_str()).expect("a name").bounds().position())
        .collect()
}

#[test]
fn tiles_stack_in_a_narrow_window_and_sit_side_by_side_in_a_wide_one() {
    let area = crowd(2);
    let narrow = names_at(&area, 2, (420.0, 800.0));
    let [first, second] = narrow.as_slice() else { panic!("{narrow:?}") };
    assert!((first.x - second.x).abs() < 1.0 && second.y > first.y + 100.0, "{narrow:?}");

    let wide = names_at(&area, 2, (1400.0, 600.0));
    let [first, second] = wide.as_slice() else { panic!("{wide:?}") };
    assert!((first.y - second.y).abs() < 1.0 && second.x > first.x + 100.0, "{wide:?}");
}

#[test]
fn the_others_go_below_a_large_tile_in_a_narrow_window_and_beside_it_in_a_wide_one() {
    let mut area = crowd(3);
    let picked = Slot::Person(UserId::new("@p100:example.org"));
    area.stage_update(StageMsg::Focus(picked));

    let narrow = names_at(&area, 3, (420.0, 800.0));
    let [large, second, third] = narrow.as_slice() else { panic!("{narrow:?}") };
    assert!(second.y > large.y + 50.0 && third.y > large.y + 50.0, "{narrow:?}");
    assert!((large.x - second.x).abs() < 1.0, "{narrow:?}");

    let wide = names_at(&area, 3, (1400.0, 700.0));
    let [large, second, third] = wide.as_slice() else { panic!("{wide:?}") };
    assert!(second.x > large.x + 500.0 && third.x > large.x + 500.0, "{wide:?}");
}

/// The names on the tiles of a page are as far from each other in every row, so none is cut off.
#[test]
fn every_row_of_a_page_is_as_high() {
    let mut area = crowd(60);
    press(&mut area, SHOW_GRID);
    let mut ui = simulator(area.view(&photon_iced::tile_chrome::Faces::default()));
    let mut rows: Vec<f32> = (100..160)
        .filter_map(|n| ui.find(format!("p{n}").as_str()).ok())
        .map(|name| name.bounds().y)
        .collect();
    rows.dedup();
    let next = rows.iter().skip(1);
    let steps: Vec<f32> = rows.iter().zip(next).map(|(row, next)| next - row).collect();
    let first = steps.first().copied().unwrap_or_default();
    assert!(steps.len() > 3, "{rows:?}");
    assert!(steps.iter().all(|step| (step - first).abs() < 1.0), "{steps:?}");
}

fn area_lacks(area: &CallArea, text: &str) -> bool {
    !shows(area, text)
}
