//! Opening a person's profile card through the core (spec 018), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::panic)]

mod support;

use photon_client::RoomMember;
use photon_api::profiles::{Presence, ProfileCardVm, ProfileEdit, ProfileSaveFailure, ProfilesApi};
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
    let Value::Object(bob) = json!({
        "displayname": "Bob",
        "com.alisonjenkins.photon.about": "hi",
        "com.girlkisserwx.pronouns": { "summary": "he/him" },
    }) else {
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
    assert_eq!(card.pronouns.as_deref(), Some("he/him"));
    assert_eq!(card.mutual_rooms.len(), 1);
    assert!(!card.loading);

    core.close_profile();
    assert!(core.profile_card().snapshot().is_none());
}

#[test]
fn saving_my_profile_shows_on_my_open_card() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    let me = core
        .parse_user_id(USER)
        .unwrap_or_else(|| panic!("a user id"));
    if let Some(fetch) = core.open_profile(&session, me, None) {
        block_on(fetch);
    }

    block_on(core.save_profile(&session, ProfileEdit::DisplayName(Some(" Alice ".into()))))
        .unwrap_or_else(|error| panic!("{error}"));
    block_on(core.save_profile(
        &session,
        ProfileEdit::Status {
            emoji: Some("🎮".into()),
            text: Some("Gaming".into()),
        },
    ))
    .unwrap_or_else(|error| panic!("{error}"));

    let card = card(&core);
    assert_eq!(card.title.as_ref(), "Alice");
    let status = card.status.unwrap_or_else(|| panic!("a status"));
    assert_eq!(status.emoji.as_deref(), Some("🎮"));
    assert_eq!(status.text.as_deref(), Some("Gaming"));
    assert!(!card.loading);
}

#[test]
fn my_new_picture_shows_on_my_open_card_until_i_remove_it() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    let me = core
        .parse_user_id(USER)
        .unwrap_or_else(|| panic!("a user id"));
    if let Some(fetch) = core.open_profile(&session, me, None) {
        block_on(fetch);
    }
    assert_eq!(card(&core).avatar, None);

    let png = b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82".to_vec();
    block_on(core.save_profile(&session, ProfileEdit::Picture(png)))
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(card(&core).avatar.is_some(), "the card has no new picture");

    block_on(core.save_profile(&session, ProfileEdit::NoPicture))
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(card(&core).avatar, None);
}

#[test]
fn a_file_that_is_no_picture_is_refused_without_asking_the_server() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    client.fail_always(photon_client::fake::Operation::SaveProfile, "asked");
    let refused =
        block_on(core.save_profile(&session, ProfileEdit::Picture(b"<svg/>".to_vec())));
    assert_eq!(refused, Err(ProfileSaveFailure::NotAPicture));
}

#[test]
fn a_bad_time_zone_is_refused_without_asking_the_server() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    // Were the server asked, this failure would be the answer instead.
    client.fail_always(photon_client::fake::Operation::SaveProfile, "asked");
    let refused =
        block_on(core.save_profile(&session, ProfileEdit::TimeZone(Some("not a zone".into()))));
    assert_eq!(refused, Err(ProfileSaveFailure::NotATimeZone));
}

#[test]
fn the_card_shows_their_presence_and_a_refresh_keeps_it_fresh_while_open() {
    let client = fake_client();
    client.set_seen_presence(BOB, photon_client::SeenPresence::Busy);
    let (core, session) = signed_in_core(&client);
    let bob = core
        .parse_user_id(BOB)
        .unwrap_or_else(|| panic!("a user id"));

    let fetch = core.open_profile(&session, bob, None);
    block_on(fetch.unwrap_or_else(|| panic!("the core fetches the profile")));
    assert_eq!(card(&core).presence, Some(Presence::DoNotDisturb));

    client.set_seen_presence(BOB, photon_client::SeenPresence::Online);
    core.set_presence_refresh(std::time::Duration::from_millis(1));
    let refresh = core
        .presence_refresh()
        .unwrap_or_else(|| panic!("an open card refreshes"));
    assert!(
        core.presence_refresh().is_none(),
        "one refresh at a time for a card"
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    runtime.block_on(refresh);
    assert_eq!(card(&core).presence, Some(Presence::Online));

    core.close_profile();
    assert!(
        core.presence_refresh().is_none(),
        "nothing refreshes once it closes"
    );
}

#[test]
fn a_refresh_dropped_before_it_ends_lets_the_next_one_start() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    let bob = core
        .parse_user_id(BOB)
        .unwrap_or_else(|| panic!("a user id"));
    let fetch = core.open_profile(&session, bob, None);
    block_on(fetch.unwrap_or_else(|| panic!("the core fetches the profile")));

    drop(core.presence_refresh());

    assert!(
        core.presence_refresh().is_some(),
        "a dropped refresh still holds the card's one refresh"
    );
}

#[test]
fn a_card_opened_from_a_room_leads_with_their_name_there() {
    let Value::Object(bob) = json!({ "displayname": "Bob" }) else {
        panic!("an object")
    };
    let games = "!games:example.org";
    let client = fake_client()
        .with_profile(BOB, bob)
        .with_room(room_summary(games), Vec::new())
        .with_members(
            games,
            vec![
                member(USER),
                RoomMember {
                    display_name: Some("Captain".to_owned()),
                    ..member(BOB)
                },
            ],
        );
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).unwrap_or_else(|error| panic!("{error:?}"));
    core.poll_room_list(&session);
    let bob = core
        .parse_user_id(BOB)
        .unwrap_or_else(|| panic!("a user id"));
    let room = core
        .room_list()
        .snapshot()
        .iter()
        .find(|row| row.id.as_str() == games)
        .map_or_else(|| panic!("the room is listed"), |row| row.id.clone());

    let fetch = core.open_profile(&session, bob.clone(), Some(room));
    block_on(fetch.unwrap_or_else(|| panic!("the core fetches the profile")));
    let shown = card(&core);
    assert_eq!(shown.title.as_ref(), "Captain");
    assert_eq!(shown.also_known_as.as_deref(), Some("Bob"));

    let fetch = core.open_profile(&session, bob, None);
    if let Some(fetch) = fetch {
        block_on(fetch);
    }
    let shown = card(&core);
    assert_eq!(
        shown.title.as_ref(),
        "Bob",
        "away from the room, their global name"
    );
    assert_eq!(shown.also_known_as, None);
}

/// The wall clock the next test reads: 2026-07-01 12:34:56 UTC, then a minute on.
static NOW_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1_782_909_296_000);

fn test_clock() -> u64 {
    NOW_MS.load(std::sync::atomic::Ordering::Relaxed)
}

#[test]
fn the_card_shows_the_time_where_they_are_and_keeps_it_to_the_minute() {
    let Value::Object(bob) = json!({ "displayname": "Bob", "m.tz": "Europe/London" }) else {
        panic!("an object")
    };
    let client = fake_client().with_profile(BOB, bob);
    let (core, session) = signed_in_core(&client);
    core.set_wall_clock(test_clock);
    let bob = core
        .parse_user_id(BOB)
        .unwrap_or_else(|| panic!("a user id"));

    let fetch = core.open_profile(&session, bob, None);
    block_on(fetch.unwrap_or_else(|| panic!("the core fetches the profile")));
    let shown = card(&core);
    assert_eq!(shown.local_time.as_deref(), Some("13:34"), "summer time");
    assert_eq!(
        shown.time_line().as_deref(),
        Some("Local time: 13:34 (Europe/London)")
    );

    NOW_MS.fetch_add(60_000, std::sync::atomic::Ordering::Relaxed);
    core.set_presence_refresh(std::time::Duration::from_millis(1));
    let refresh = core
        .presence_refresh()
        .unwrap_or_else(|| panic!("an open card refreshes"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap_or_else(|error| panic!("{error}"));
    runtime.block_on(refresh);
    assert_eq!(
        card(&core).local_time.as_deref(),
        Some("13:35"),
        "a refresh moves the clock on though their presence is unchanged"
    );
}

#[test]
fn my_own_name_and_picture_are_read_and_follow_a_change() {
    let Value::Object(mine) = json!({ "displayname": "Ada", "avatar_url": "mxc://example.org/a" })
    else {
        panic!("an object")
    };
    let client = fake_client().with_profile(USER, mine);
    let (core, session) = signed_in_core(&client);
    let read = core.read_me(&session);
    let short = USER.trim_start_matches('@').split(':').next();
    assert_eq!(Some(core.me().snapshot().name.as_ref()), short, "until it is read");
    block_on(read);
    let me = core.me().snapshot();
    assert_eq!(me.name.as_ref(), "Ada");
    assert_eq!(me.avatar.as_deref(), Some("mxc://example.org/a"));

    let own = core.parse_user_id(USER).unwrap_or_else(|| panic!("a user id"));
    block_on(core.open_profile(&session, own, None).unwrap_or_else(|| panic!("a fetch")));
    let edit = ProfileEdit::DisplayName(Some("Countess".to_owned()));
    block_on(core.save_profile(&session, edit)).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(core.me().snapshot().name.as_ref(), "Countess");
}
