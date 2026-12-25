//! Choosing how a room notifies (spec 021 R7), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::room_info::{RoomInfoApi, RoomInfoVm};
use photon_api::room_notify::{AlertSound, NotifyMode, RoomAlerts, RoomNotify, RoomNotifyApi};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use support::{block_on, fake_client, fake_core, fresh_signed_in, room_summary};

const GAMES: &str = "!games:example.org";
const WORK: &str = "!work:example.org";

fn opened() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_room(room_summary(WORK), Vec::new());
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    show(&core, &session, GAMES);
    (core, session, client)
}

fn show(core: &FakeCore, session: &Session<SignedIn>, room: &str) {
    let read = core.open_room_info(session, RoomId::new(room));
    assert!(block_on(read.expect("the panel opens")));
}

fn panel(core: &FakeCore) -> RoomInfoVm {
    core.room_info()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("no panel is open"))
}

fn chosen(core: &FakeCore) -> Option<NotifyMode> {
    panel(core).notify.expect("the room was read").chosen
}

#[test]
fn a_choice_shows_at_once_and_is_kept_on_the_server() {
    let (core, session, _) = opened();
    let usual = NotifyMode::All;
    assert_eq!(
        panel(&core).notify,
        Some(RoomNotify {
            chosen: None,
            usual
        })
    );

    let mute = Some(NotifyMode::Mute);
    let save = core.set_room_notify(&session, RoomId::new(GAMES), mute);
    assert_eq!(chosen(&core), mute, "it waits for the server");
    let again = core.set_room_notify(&session, RoomId::new(GAMES), None);
    assert!(again.is_none(), "two saves at once can end in either order");
    assert!(block_on(save.expect("it is sent")));
    assert!(!panel(&core).notify_saving && !panel(&core).notify_failed);

    show(&core, &session, WORK);
    assert_eq!(chosen(&core), None, "another room was muted");
    show(&core, &session, GAMES);
    assert_eq!(chosen(&core), mute);

    let save = core.set_room_notify(&session, RoomId::new(GAMES), None);
    assert!(block_on(save.expect("it is sent")));
    show(&core, &session, GAMES);
    assert_eq!(chosen(&core), None);
}

#[test]
fn a_refused_choice_goes_back_and_says_so_until_the_next() {
    let (core, session, client) = opened();
    client.fail_next(Operation::SetRoomNotify, "no");
    let choose = |mode| core.set_room_notify(&session, RoomId::new(GAMES), Some(mode));
    assert!(!block_on(choose(NotifyMode::Mute).expect("it is sent")));
    assert!(panel(&core).notify_failed);
    assert_eq!(chosen(&core), None, "a choice that was not saved still shows");

    assert!(block_on(choose(NotifyMode::Mentions).expect("it is sent")));
    assert!(!panel(&core).notify_failed);
    assert_eq!(chosen(&core), Some(NotifyMode::Mentions));
}

#[test]
fn a_change_read_while_a_choice_is_being_saved_does_not_undo_it() {
    let (core, session, client) = opened();
    let mute = Some(NotifyMode::Mute);
    let save = core.set_room_notify(&session, RoomId::new(GAMES), mute);
    client.set_topic(GAMES, "Friday");
    assert!(block_on(core.follow_room_info().expect("it is followed")));
    assert_eq!(panel(&core).topic.as_deref(), Some("Friday"));
    assert_eq!(chosen(&core), mute);
    assert!(block_on(save.expect("it is sent")));
    assert_eq!(chosen(&core), mute);
}

#[test]
fn a_choice_for_a_room_whose_panel_is_not_open_changes_no_panel() {
    let (core, session, _) = opened();
    let mute = Some(NotifyMode::Mute);
    let save = core.set_room_notify(&session, RoomId::new(WORK), mute);
    show(&core, &session, GAMES);
    assert!(block_on(save.expect("it is sent")));
    assert_eq!(chosen(&core), None);
    show(&core, &session, WORK);
    assert_eq!(chosen(&core), mute);
}

#[test]
fn how_a_room_alerts_shows_at_once_and_goes_with_the_account() {
    let (core, session, _) = opened();
    assert_eq!(panel(&core).alerts, RoomAlerts::default());
    let quiet = RoomAlerts {
        pop_ups: false,
        sound: AlertSound::All,
    };
    core.set_room_alerts(&RoomId::new(GAMES), quiet);
    assert_eq!(panel(&core).alerts, quiet);
    show(&core, &session, WORK);
    assert_eq!(panel(&core).alerts, RoomAlerts::default());
    show(&core, &session, GAMES);
    assert_eq!(panel(&core).alerts, quiet, "it was kept");

    block_on(core.sign_out(session));
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    show(&core, &session, GAMES);
    assert_eq!(panel(&core).alerts, RoomAlerts::default());
}
