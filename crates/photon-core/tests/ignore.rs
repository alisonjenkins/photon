//! Ignoring people, over the fake client (spec 021 S9). Which answers are dropped is checked in
//! `src/ignore.rs`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::UserId;
use photon_api::ignore::IgnoreApi;
use photon_api::rooms::RoomOpenState;
use photon_api::rooms::RoomsApi;
use photon_api::rooms::RoomsFailure;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::settings::SettingsApi;
use photon_client::Membership;
use photon_client::RoomSummary;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::{block_on, fake_client, fresh_signed_in, room_summary, signed_in_core};

const EVE: &str = "@eve:example.org";

fn ignored(core: &FakeCore) -> Option<Vec<String>> {
    let shown = core.ignored().snapshot();
    let people = shown.people.as_ref()?;
    Some(people.iter().map(ToString::to_string).collect())
}

#[test]
fn a_change_shows_at_once_who_is_then_ignored() {
    let (core, session) = signed_in_core(&fake_client());
    let eve = UserId::new(EVE);
    let change = core.set_ignored(&session, eve.clone(), true);
    assert_eq!(core.ignored().snapshot().changing, Some(eve.clone()));
    let second = core.set_ignored(&session, UserId::new("@bob:example.org"), true);
    assert!(second.is_none(), "two changes at once");
    block_on(change.expect("nothing else is changing"));
    assert_eq!(ignored(&core), Some(vec![EVE.to_owned()]));
    assert_eq!(core.ignored().snapshot().ignores(&eve), Some(true));

    let change = core.set_ignored(&session, eve, false);
    block_on(change.expect("the first change ended"));
    assert_eq!(ignored(&core), Some(Vec::new()));
}

#[test]
fn oneself_cannot_be_ignored() {
    let (core, session) = signed_in_core(&fake_client());
    let own = session.user().user_id.clone();
    assert!(core.set_ignored(&session, own, true).is_none());
}

#[test]
fn a_refused_change_says_why_and_changes_nobody() {
    let client = fake_client().with_ignored(EVE);
    let (core, session) = signed_in_core(&client);
    block_on(core.read_ignored(&session));
    client.fail_next(Operation::SetIgnored, "no");
    let change = core.set_ignored(&session, UserId::new(EVE), false);
    block_on(change.expect("nothing else is changing"));
    assert_eq!(ignored(&core), Some(vec![EVE.to_owned()]));
    assert!(core.ignored().snapshot().failure.is_some());
}

#[test]
fn signing_out_forgets_who_was_ignored() {
    let (core, session) = signed_in_core(&fake_client().with_ignored(EVE));
    block_on(core.read_ignored(&session));
    assert_eq!(ignored(&core), Some(vec![EVE.to_owned()]));
    drop(core.sign_out(session));
    assert_eq!(ignored(&core), None);
}

#[test]
fn the_row_of_ignored_people_shows_once_a_gui_asks_for_them() {
    let (core, session) = signed_in_core(&fake_client());
    let shown = || {
        let settings = core.settings().snapshot();
        settings
            .pages
            .iter()
            .filter(|page| page.info.id == "privacy")
            .any(|page| page.rows.iter().any(|row| row.id == "ignored"))
    };
    assert!(!shown());
    block_on(core.read_ignored(&session));
    assert!(shown());
}

fn invite(room_id: &str) -> RoomSummary {
    let mut room = room_summary(room_id);
    room.membership = Membership::Invited;
    room
}

/// Eve sent two invites and Bob one; Eve's first is open.
fn invited() -> (FakeClient, FakeCore, Session<SignedIn>) {
    let client = fake_client()
        .with_room(invite("!a:example.org"), Vec::new())
        .with_room(invite("!b:example.org"), Vec::new())
        .with_room(invite("!c:example.org"), Vec::new())
        .with_inviter("!a:example.org", EVE, None)
        .with_inviter("!b:example.org", "@bob:example.org", None)
        .with_inviter("!c:example.org", EVE, None);
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room(&session, RoomId::new("!a:example.org"))).expect("the card opens");
    (client, core, session)
}

fn listed(core: &FakeCore) -> Vec<String> {
    let rooms = core.room_list().snapshot();
    rooms.iter().map(|room| room.id.to_string()).collect()
}

#[test]
fn refusing_someones_invites_ignores_them_and_leaves_other_peoples() {
    let (client, core, session) = invited();
    let refused = core.refuse_invites_from(&session, UserId::new(EVE));
    let second = core.refuse_invites_from(&session, UserId::new(EVE));
    assert_eq!(block_on(second), Err(RoomsFailure::Busy));
    assert_eq!(block_on(refused), Ok(()));

    assert_eq!(ignored(&core), Some(vec![EVE.to_owned()]));
    assert!(client.invites_from(EVE).is_empty());
    assert!(listed(&core).contains(&"!b:example.org".to_owned()));
    assert!(!listed(&core).contains(&"!c:example.org".to_owned()));
    let rooms = core.rooms().snapshot();
    assert_eq!(rooms.open, RoomOpenState::Idle);
    assert!(!rooms.invite.busy);
}

#[test]
fn invites_stay_when_their_sender_cannot_be_ignored() {
    let (client, core, session) = invited();
    client.fail_next(Operation::SetIgnored, "secret-internal-detail");
    let refused = block_on(core.refuse_invites_from(&session, UserId::new(EVE)));

    assert!(refused.is_err());
    assert_eq!(client.invites_from(EVE).len(), 2);
    let rooms = core.rooms().snapshot();
    assert_eq!(rooms.invite.failure, refused.err());
    assert!(matches!(rooms.open, RoomOpenState::Invited { .. }));
    assert!(!rooms.invite.busy);
}

#[test]
fn one_invite_that_cannot_be_declined_does_not_keep_the_others() {
    let (client, core, session) = invited();
    client.fail_next(Operation::DeclineInvite, "secret-internal-detail");
    let refused = block_on(core.refuse_invites_from(&session, UserId::new(EVE)));

    assert!(refused.is_err());
    assert_eq!(client.invites_from(EVE).len(), 1);
    assert_eq!(core.rooms().snapshot().invite.failure, refused.err());

    let again = block_on(core.refuse_invites_from(&session, UserId::new(EVE)));
    assert_eq!(again, Ok(()));
    assert!(client.invites_from(EVE).is_empty());
}

#[test]
fn a_change_of_who_is_ignored_keeps_invites_from_being_refused() {
    let (client, core, session) = invited();
    let change = core.set_ignored(&session, UserId::new("@bob:example.org"), true);
    let refused = block_on(core.refuse_invites_from(&session, UserId::new(EVE)));

    assert_eq!(refused, Err(RoomsFailure::Busy));
    assert!(!core.rooms().snapshot().invite.busy);
    assert_eq!(client.invites_from(EVE).len(), 2);
    drop(change);
}

#[test]
fn the_invites_of_the_next_account_stay() {
    let (client, core, session) = invited();
    let refusing = core.refuse_invites_from(&session, UserId::new(EVE));
    drop(block_on(core.sign_out(session)));
    let next = fresh_signed_in(&core);
    let change = core.set_ignored(&next, UserId::new(EVE), true);
    block_on(change.expect("nothing else is changed"));
    let _ = block_on(refusing);
    assert_eq!(client.invites_from(EVE).len(), 2);
}
