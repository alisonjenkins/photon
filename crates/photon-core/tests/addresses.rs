//! A room's addresses in its panel (spec 021 R10), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::addresses::{AddressEdit, AddressFailure, AddressesApi, AddressesVm, RoomAddresses};
use photon_api::room_info::RoomInfoApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_client::RoomPowers;
use photon_client::fake::{FakeClient, Operation};
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, room_summary, signed_in};

const GAMES: &str = "!games:example.org";
const CHESS: &str = "!chess:example.org";

struct Opened {
    core: FakeCore,
    session: Session<SignedIn>,
    client: FakeClient,
    port: FakePort,
}

/// The panel of [`GAMES`] is open and its addresses are read.
fn opened(edit_room: bool) -> Opened {
    let mut room = room_summary(GAMES);
    room.powers = RoomPowers {
        edit_room,
        ..RoomPowers::default()
    };
    let client = fake_client()
        .with_room(room, Vec::new())
        .with_room(room_summary(CHESS), Vec::new());
    let port = FakePort::new(client.clone());
    let (core, entry) = Core::new(port.clone());
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let read = core.open_room_info(&session, RoomId::new(GAMES));
    assert!(
        core.load_addresses(&session).is_none(),
        "read before the room was"
    );
    assert!(block_on(read.expect("the panel opens")));
    let load = core.load_addresses(&session).expect("they are read");
    assert!(shown(&core).busy && core.load_addresses(&session).is_none());
    block_on(load);
    port.take_requests();
    Opened {
        core,
        session,
        client,
        port,
    }
}

fn shown(core: &FakeCore) -> AddressesVm {
    let panel = core.room_info().snapshot();
    let panel = panel.as_ref().as_ref();
    panel
        .unwrap_or_else(|| panic!("no panel is open"))
        .addresses
        .clone()
}

fn read(core: &FakeCore) -> RoomAddresses {
    shown(core).read.expect("they were read")
}

impl Opened {
    fn change(&self, edit: AddressEdit) -> bool {
        let change = self.core.change_addresses(&self.session, edit);
        block_on(change.expect("it is sent"))
    }
}

#[test]
fn addresses_are_added_led_by_another_and_removed() {
    let opened = opened(true);
    assert_eq!(read(&opened.core).main, None);
    assert!(opened.change(AddressEdit::Add("games".to_owned())));
    assert!(opened.change(AddressEdit::Add("#play:example.org".to_owned())));
    let games: Arc<str> = Arc::from("#games:example.org");
    let play: Arc<str> = Arc::from("#play:example.org");
    let now = read(&opened.core);
    assert_eq!((now.main, &*now.others), (Some(games.clone()), &[play.clone()][..]));

    assert!(opened.change(AddressEdit::MakeMain(play.clone())));
    let now = read(&opened.core);
    assert_eq!((now.main, &*now.others), (Some(play), &[games.clone()][..]));

    assert!(opened.change(AddressEdit::Remove(games)));
    assert!(read(&opened.core).others.is_empty());
}

#[test]
fn the_room_is_listed_and_taken_out_again() {
    let opened = opened(true);
    for listed in [true, false] {
        assert!(opened.change(AddressEdit::List(listed)));
        assert_eq!(read(&opened.core).listed, listed);
    }
}

#[test]
fn an_address_of_another_room_is_said_to_be_taken() {
    let opened = opened(true);
    let theirs = photon_client::AddressEdit::Add("#games:example.org".to_owned());
    block_on(opened.client.change_addresses(CHESS, theirs)).expect("chess has it");
    assert!(!opened.change(AddressEdit::Add("games".to_owned())));
    let now = shown(&opened.core);
    assert_eq!(now.failure, Some(AddressFailure::Taken));
    assert!(!now.busy && now.read.is_some());
}

#[test]
fn a_homeserver_that_lists_no_rooms_is_said_not_to_allow_it() {
    let opened = opened(true);
    opened.client.list_no_rooms();
    assert!(!opened.change(AddressEdit::List(true)));
    let now = shown(&opened.core);
    assert_eq!(now.failure, Some(AddressFailure::Refused));
    assert!(now.read.is_some_and(|read| !read.listed));
}

#[test]
fn what_is_refused_or_changes_nothing_is_not_sent() {
    let opened = opened(true);
    let try_it = |edit| {
        let sent = opened.core.change_addresses(&opened.session, edit);
        assert!(sent.is_none());
        let now = shown(&opened.core);
        assert!(!now.busy);
        now.failure
    };
    let typed = |typed: &str| AddressEdit::Add(typed.to_owned());
    assert_eq!(try_it(typed("two words")), Some(AddressFailure::BadAddress));
    assert_eq!(
        try_it(typed("#a:elsewhere.org")),
        Some(AddressFailure::OtherServer)
    );
    assert_eq!(try_it(AddressEdit::List(false)), None);
    assert!(opened.port.take_requests().is_empty());
}

#[test]
fn addresses_are_only_read_without_the_power() {
    let opened = opened(false);
    let sent = opened
        .core
        .change_addresses(&opened.session, AddressEdit::List(true));
    assert!(sent.is_none());
    assert_eq!(shown(&opened.core).failure, Some(AddressFailure::NotAllowed));
    assert!(opened.port.take_requests().is_empty());
}

#[test]
fn a_failure_is_said_and_can_be_tried_again() {
    let opened = opened(true);
    opened.client.fail_next(Operation::ChangeAddresses, "no");
    assert!(!opened.change(AddressEdit::List(true)));
    assert_eq!(shown(&opened.core).failure, Some(AddressFailure::Failed));
    assert!(opened.change(AddressEdit::List(true)));
    assert_eq!(shown(&opened.core).failure, None);

    opened.client.fail_next(Operation::RoomAddresses, "no");
    block_on(
        opened
            .core
            .load_addresses(&opened.session)
            .expect("they are read"),
    );
    let now = shown(&opened.core);
    assert_eq!(now.failure, Some(AddressFailure::NotRead));
    assert!(now.read.is_some(), "what was known is gone");
}

#[test]
fn addresses_that_arrive_for_a_closed_panel_are_dropped() {
    let opened = opened(true);
    let load = opened.core.load_addresses(&opened.session);
    let again = opened
        .core
        .open_room_info(&opened.session, RoomId::new(CHESS));
    block_on(load.expect("they are read"));
    assert_eq!(shown(&opened.core), AddressesVm::default());
    assert!(block_on(again.expect("the panel opens")));
}
