//! Opening a room's member list through the core (spec 018 US2), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::panic, clippy::indexing_slicing)]

mod support;

use elementium_client::RoomMember;
use photon_api::RoomId;
use photon_api::members::{MemberGroup, MembersApi, MembersVm};
use support::{USER, block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";

fn member(user_id: &str, name: &str, power_level: i64) -> RoomMember {
    RoomMember {
        user_id: user_id.to_owned(),
        display_name: Some(name.to_owned()),
        avatar: None,
        power_level,
    }
}

fn list(core: &impl MembersApi) -> MembersVm {
    core.members()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("no list is open"))
}

#[test]
fn a_rooms_members_are_listed_by_role_and_the_list_closes() {
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_members(
            GAMES,
            vec![
                member(USER, "Alice", 100),
                member("@bob:example.org", "Bob", 0),
                member("@cat:example.org", "Cat", 50),
            ],
        );
    let (core, session) = signed_in_core(&client);

    let read = core
        .open_members(&session, RoomId::new(GAMES))
        .unwrap_or_else(|| panic!("the core reads the members"));
    assert!(
        list(&core).loading,
        "the list shows before the members arrive"
    );
    block_on(read);

    let shown = list(&core);
    assert_eq!(shown.count, 3);
    let groups: Vec<_> = shown.groups.iter().map(|group| group.group).collect();
    assert_eq!(
        groups,
        [
            MemberGroup::Admins,
            MemberGroup::Moderators,
            MemberGroup::Members
        ]
    );
    assert!(shown.groups[0].members[0].is_me);

    core.close_members();
    assert!(core.members().snapshot().is_none());
}
