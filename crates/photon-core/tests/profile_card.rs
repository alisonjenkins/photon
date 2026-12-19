//! Opening a person's profile card through the core (spec 018), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::panic)]

mod support;

use elementium_client::RoomMember;
use photon_api::profiles::{ProfileCardVm, ProfilesApi};
use photon_api::rooms::RoomsApi;
use photon_api::timeline::TimelineApi;
use serde_json::{Value, json};
use support::{USER, block_on, fake_client, room_summary, signed_in_core};

const BOB: &str = "@bob:example.org";

fn member(user_id: &str) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
    }
}

fn card(core: &impl ProfilesApi) -> ProfileCardVm {
    core.profile_card()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("no card is open"))
}

#[test]
fn a_card_opens_and_fills_in_from_the_server_and_the_room_list() {
    let Value::Object(bob) =
        json!({ "displayname": "Bob", "com.alisonjenkins.photon.about": "hi" })
    else {
        panic!("an object")
    };
    let client = fake_client()
        .with_profile(BOB, bob)
        .with_room(room_summary("!games:example.org"), Vec::new())
        .with_members("!games:example.org", vec![member(USER), member(BOB)]);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).unwrap_or_else(|error| panic!("{error:?}"));
    core.poll_room_list(&session);
    let bob_id = core
        .parse_user_id(BOB)
        .unwrap_or_else(|| panic!("a user id"));

    let fetch = core.open_profile(&session, bob_id, None);
    assert!(
        card(&core).loading,
        "the card shows before the server answers"
    );
    block_on(fetch.unwrap_or_else(|| panic!("the core fetches the profile")));

    let card = card(&core);
    assert_eq!(card.title.as_ref(), "Bob");
    assert_eq!(card.about.as_deref(), Some("hi"));
    assert_eq!(card.mutual_rooms.len(), 1);
    assert!(!card.loading);

    core.close_profile();
    assert!(core.profile_card().snapshot().is_none());
}
