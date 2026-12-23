//! The date and time page changes what is on screen at once, not only the next message.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::settings::{Edit, SettingsApi};
use photon_api::timeline::TimelineApi;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary};

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(RoomId::new(room).as_str()));
    core.pump();
}

fn time(core: &FakeCore) -> String {
    let rows = core.timeline().snapshot().rows.clone();
    rows.first().expect("a message is shown").time.to_string()
}

#[test]
fn a_chosen_zone_and_clock_reach_the_messages_shown_and_the_next_room() {
    let client = fake_client()
        // Both at 2023-11-14 22:13 UTC.
        .with_room(room_summary(ROOM), vec![message_from_other("a", "hello")])
        .with_room(room_summary(OTHER), vec![message_from_other("b", "hi")]);
    let core = fake_core(&client);
    let _session = fresh_signed_in(&core);
    show(&core, ROOM);
    let edit = |row, edit| core.edit_setting("time", row, edit).expect("it is taken");

    edit("zone", Edit::Choose(2));
    edit("zone-name", Edit::Text("Asia/Kolkata".to_owned()));
    assert_eq!(time(&core), "03:43");
    edit("hours", Edit::Choose(1));
    assert_eq!(time(&core), "3:43 am");

    show(&core, OTHER);
    assert_eq!(time(&core), "3:43 am");
    edit("zone", Edit::Choose(1));
    assert_eq!(time(&core), "10:13 pm");
}
