//! Friends, over the fake client (backlog B109). Which answers are dropped is checked in
//! `src/friends.rs`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;

use photon_api::UserId;
use photon_api::friends::Friend;
use photon_api::friends::FriendsApi;
use photon_api::profiles::Presence;
use photon_api::profiles::ProfilesApi;
use photon_api::session::SessionApi;
use photon_client::SeenPresence;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use serde_json::json;
use support::{block_on, fake_client, signed_in_core};

const BOB: &str = "@bob:example.org";
const EVE: &str = "@eve:example.org";

fn friends(core: &FakeCore) -> Vec<Friend> {
    let shown = core.friends().snapshot();
    shown
        .people
        .as_ref()
        .map_or_default(|people| people.to_vec())
}

fn named(name: &str) -> serde_json::Map<String, serde_json::Value> {
    let fields = json!({ "displayname": name, "avatar_url": "mxc://example.org/face" });
    fields.as_object().cloned().expect("an object")
}

#[test]
fn the_open_list_names_the_friends_and_says_who_is_around() {
    let client = fake_client()
        .with_friend(BOB)
        .with_friend(EVE)
        .with_profile(EVE, named("Alice"));
    client.set_seen_presence(EVE, SeenPresence::Online);
    let (core, session) = signed_in_core(&client);
    block_on(core.open_friends(&session));
    assert!(core.friends().snapshot().open);
    let shown = friends(&core);
    let names: Vec<_> = shown.iter().map(|friend| &*friend.name).collect();
    assert_eq!(names, [BOB, "Alice"], "in the order of names");
    let eve = shown.last().expect("two friends");
    assert_eq!(eve.presence, Some(Presence::Online));
    assert_eq!(eve.avatar.as_deref(), Some("mxc://example.org/face"));
}

#[test]
fn presences_are_asked_for_again_only_while_the_list_is_open() {
    let client = fake_client().with_friend(BOB);
    let (core, session) = signed_in_core(&client);
    core.set_presence_refresh(Duration::ZERO);
    assert!(core.friends_refresh().is_none(), "nothing is open");
    block_on(core.open_friends(&session));
    client.set_seen_presence(BOB, SeenPresence::Busy);
    let refresh = core.friends_refresh().expect("the list is open");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    runtime.block_on(refresh);
    let presence = friends(&core).first().and_then(|friend| friend.presence);
    assert_eq!(presence, Some(Presence::DoNotDisturb));
    core.close_friends();
    assert!(core.friends_refresh().is_none());
}

#[test]
fn nobody_is_asked_about_until_the_user_looks_again() {
    let client = fake_client().with_friend(BOB);
    let (core, session) = signed_in_core(&client);
    core.set_presence_refresh(Duration::ZERO);
    block_on(core.open_friends(&session));
    client.set_seen_presence(BOB, SeenPresence::Online);
    core.looks_at_people(false);
    let mut refresh = core.friends_refresh().expect("the list is open");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("a runtime");
    let shown = || friends(&core).first().and_then(|friend| friend.presence);
    let away = Duration::from_millis(50);
    runtime
        .block_on(async { tokio::time::timeout(away, &mut refresh).await })
        .expect_err("it asked while the user looked elsewhere");
    assert_eq!(shown(), Some(Presence::Offline));
    core.looks_at_people(true);
    runtime.block_on(refresh);
    assert_eq!(shown(), Some(Presence::Online));
}

#[test]
fn someone_is_added_and_taken_off_one_at_a_time() {
    let (core, session) = signed_in_core(&fake_client());
    let eve = UserId::new(EVE);
    let change = core.set_friend(&session, eve.clone(), true);
    assert_eq!(core.friends().snapshot().changing, Some(eve.clone()));
    let second = core.set_friend(&session, UserId::new(BOB), true);
    assert!(second.is_none(), "two changes at once");
    block_on(change.expect("nothing else is changing"));
    assert_eq!(core.friends().snapshot().has(&eve), Some(true));
    let change = core.set_friend(&session, eve.clone(), false);
    block_on(change.expect("the first change ended"));
    assert_eq!(core.friends().snapshot().has(&eve), Some(false));
}

#[test]
fn nobody_is_their_own_friend() {
    let (core, session) = signed_in_core(&fake_client());
    let own = session.user().user_id.clone();
    assert!(core.set_friend(&session, own, true).is_none());
}

#[test]
fn a_refused_change_says_why_and_changes_nobody() {
    let client = fake_client().with_friend(EVE);
    let (core, session) = signed_in_core(&client);
    block_on(core.read_friends(&session));
    client.fail_next(Operation::SetFriend, "no");
    let change = core.set_friend(&session, UserId::new(EVE), false);
    block_on(change.expect("nothing else is changing"));
    let shown = core.friends().snapshot();
    assert_eq!(shown.has(&UserId::new(EVE)), Some(true));
    assert!(shown.failure.is_some());
}

#[test]
fn signing_out_forgets_the_friends() {
    let (core, session) = signed_in_core(&fake_client().with_friend(EVE));
    block_on(core.open_friends(&session));
    assert_eq!(friends(&core).len(), 1);
    drop(core.sign_out(session));
    let shown = core.friends().snapshot();
    assert_eq!(shown.people, None);
    assert!(!shown.open);
}
