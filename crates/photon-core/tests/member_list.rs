//! Opening a room's member list through the core (spec 018 US2), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::panic, clippy::indexing_slicing)]

mod support;

use photon_client::{RoomMember, SeenPresence};
use photon_api::RoomId;
use photon_api::members::{MemberGroup, MembersApi, MembersVm};
use photon_api::profiles::Presence;
use photon_api::profiles::ProfilesApi;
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

#[test]
fn a_bridges_bot_is_listed_apart_from_the_people() {
    let bot = "@whatsappbot:example.org";
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_members(
            GAMES,
            vec![
                member(USER, "Alice", 0),
                member("@bob:example.org", "Bob", 0),
                member(bot, "WhatsApp bridge bot", 100),
            ],
        )
        .with_bots(GAMES, vec![bot.to_owned()]);
    let (core, session) = signed_in_core(&client);
    let read = core
        .open_members(&session, RoomId::new(GAMES))
        .unwrap_or_else(|| panic!("the core reads the members"));
    block_on(read);

    let shown = list(&core);
    assert_eq!(shown.count, 2);
    assert_eq!(shown.groups[0].group, MemberGroup::Members);
    assert_eq!(shown.groups[1].group, MemberGroup::Bots);
    assert_eq!(shown.groups[1].members[0].user.as_str(), bot);
}

fn presence_of(list: &MembersVm, user: &str) -> Option<Presence> {
    list.groups
        .iter()
        .flat_map(|group| group.members.iter())
        .find(|row| row.user.as_str() == user)
        .unwrap_or_else(|| panic!("{user} is not listed"))
        .presence
}

#[test]
fn members_show_their_presence_and_a_refresh_keeps_it_fresh_while_open() {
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
    client.set_seen_presence("@bob:example.org", SeenPresence::Busy);
    client.set_seen_presence("@cat:example.org", SeenPresence::Online);
    let (core, session) = signed_in_core(&client);

    let read = core
        .open_members(&session, RoomId::new(GAMES))
        .unwrap_or_else(|| panic!("the core reads the members"));
    block_on(read);

    let shown = list(&core);
    assert_eq!(
        presence_of(&shown, "@bob:example.org"),
        Some(Presence::DoNotDisturb)
    );
    assert_eq!(
        presence_of(&shown, "@cat:example.org"),
        Some(Presence::Online)
    );
    assert_eq!(
        presence_of(&shown, USER),
        None,
        "oneself is not asked about"
    );

    client.set_seen_presence("@bob:example.org", SeenPresence::Unavailable);
    core.set_presence_refresh(std::time::Duration::from_millis(1));
    let refresh = core
        .members_presence_refresh()
        .unwrap_or_else(|| panic!("an open list refreshes"));
    assert!(
        core.members_presence_refresh().is_none(),
        "one refresh at a time for a list"
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    runtime.block_on(refresh);
    assert_eq!(
        presence_of(&list(&core), "@bob:example.org"),
        Some(Presence::Away)
    );

    drop(
        core.members_presence_refresh()
            .unwrap_or_else(|| panic!("the next refresh starts once one ends")),
    );
    assert!(
        core.members_presence_refresh().is_some(),
        "a dropped refresh still holds the list's one refresh"
    );

    core.close_members();
    assert!(
        core.members_presence_refresh().is_none(),
        "nothing refreshes once it closes"
    );
}

#[test]
fn a_member_list_waits_for_the_user_to_look_before_it_asks_again() {
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_members(GAMES, vec![member("@bob:example.org", "Bob", 0)]);
    let (core, session) = signed_in_core(&client);
    core.set_presence_refresh(std::time::Duration::ZERO);
    block_on(
        core.open_members(&session, RoomId::new(GAMES))
            .unwrap_or_else(|| panic!("the core reads the members")),
    );
    client.set_seen_presence("@bob:example.org", SeenPresence::Online);
    core.looks_at_people(false);
    let mut refresh = core
        .members_presence_refresh()
        .unwrap_or_else(|| panic!("an open list refreshes"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    let away = std::time::Duration::from_millis(50);
    let asked = runtime.block_on(async { tokio::time::timeout(away, &mut refresh).await });
    assert!(asked.is_err(), "it asked while the user looked elsewhere");
    core.looks_at_people(true);
    runtime.block_on(refresh);
    assert_eq!(
        presence_of(&list(&core), "@bob:example.org"),
        Some(Presence::Online)
    );
}
