//! Constitution II for `RoomsApi`: each request runs in its own span.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_observability_test::LogCapture;
use photon_api::rooms::{NewRoom, RoomsApi};
use photon_core::{Core, FakeCore, FakePort};
use support::{block_on, signed_in};

const USER: &str = "@alice:example.org";
const SECRET: &str = "correct horse battery staple";
const INVITE: &str = "!invite:example.org";

#[test]
fn every_request_runs_in_its_own_span() {
    let capture = LogCapture::new();
    capture.install_global();
    let invited = RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: INVITE.to_owned(),
        display_name: "Book club".to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts::default(),
        membership: Membership::Invited,
        kind: RoomKind::Room,
    };
    let client = FakeClient::new()
        .with_account(USER, SECRET)
        .with_room(invited, vec![]);
    let (core, entry): (FakeCore, _) = Core::new(FakePort::new(client));
    let session = signed_in(&core, entry, USER, SECRET);

    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let room = block_on(core.create_room(
        &session,
        NewRoom {
            name: "Planning".to_owned(),
            ..NewRoom::default()
        },
    ))
    .expect("the room is created");
    block_on(core.open_room(&session, room)).expect("the room opens");
    block_on(core.start_dm(&session, "@friend:example.org".to_owned())).expect("the dm starts");
    let invite = core.parse_room_id(INVITE).expect("a room id");
    block_on(core.answer_invite(&session, invite, true)).expect("the invite is answered");

    for name in [
        "rooms.start_list",
        "rooms.create",
        "rooms.open",
        "rooms.start_dm",
        "rooms.answer_invite",
    ] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
}
