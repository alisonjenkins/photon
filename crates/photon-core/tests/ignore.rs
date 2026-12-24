//! Ignoring people, over the fake client (spec 021 S9). Which answers are dropped is checked in
//! `src/ignore.rs`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::UserId;
use photon_api::ignore::IgnoreApi;
use photon_api::session::SessionApi;
use photon_api::settings::SettingsApi;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::{block_on, fake_client, signed_in_core};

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
