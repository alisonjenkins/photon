//! Who the verification panel offers to verify: the person in the open direct message.
#![cfg(feature = "fake")]
#![allow(clippy::indexing_slicing)]

use photon_client::{Membership, RoomKind, RoomPowers, RoomSummary, UnreadCounts};
use photon_api::rooms::RoomRow;
use photon_core::row_of;
use photon_core::verify_user::{DirectPerson, direct_person};

fn row(id: &str, name: &str, kind: RoomKind) -> RoomRow {
    row_of(
        &RoomSummary {
            powers: RoomPowers::default(),
            marks: photon_client::RoomMarks::default(),
            topic: None,
            versions: photon_client::RoomVersions::default(),
            public: false,
            call: Vec::new(),
            avatar: None,
            room_id: id.to_owned(),
            display_name: name.to_owned(),
            encrypted: true,
            call_intent: photon_client::CallIntent::Unspecified,
            unread: UnreadCounts::default(),
            membership: Membership::Joined,
            kind,
        },
    )
}

fn rooms() -> Vec<RoomRow> {
    vec![
        row("!team", "Team", RoomKind::Room),
        row("!ana", "Ana", RoomKind::Direct),
    ]
}

#[test]
fn an_open_direct_message_names_the_other_person() {
    assert_eq!(
        direct_person(Some("!ana"), &rooms()),
        Some(DirectPerson {
            room_id: "!ana".to_owned(),
            name: "Ana".to_owned(),
        })
    );
}

#[test]
fn an_open_room_that_is_not_a_direct_message_offers_nobody() {
    assert_eq!(direct_person(Some("!team"), &rooms()), None);
}

#[test]
fn no_open_room_offers_nobody() {
    assert_eq!(direct_person(None, &rooms()), None);
}

#[test]
fn an_open_room_missing_from_the_list_offers_nobody() {
    assert_eq!(direct_person(Some("!gone"), &rooms()), None);
}
