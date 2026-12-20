//! Setting one's own presence through the core (spec 018 US4), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::panic)]

mod support;

use elementium_client::OwnPresence;
use photon_api::profiles::{PresenceChoice, ProfilesApi};
use support::{block_on, fake_client, signed_in_core};

#[test]
fn do_not_disturb_reaches_the_server_and_idle_shows_as_away_while_online() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);

    block_on(core.set_presence(&session, PresenceChoice::DoNotDisturb));
    assert_eq!(client.own_presence(), Some(OwnPresence::Busy));
    let vm = core.my_presence().snapshot();
    assert!(vm.do_not_disturb());
    assert!(!vm.saving);
    assert!(!vm.busy_unsupported);

    assert!(
        core.notice_idle(&session, true).is_none(),
        "idle changes nothing others see while busy"
    );

    block_on(core.set_presence(&session, PresenceChoice::Online));
    assert_eq!(client.own_presence(), Some(OwnPresence::Unavailable));
    block_on(
        core.notice_idle(&session, false)
            .unwrap_or_else(|| panic!("coming back sends online")),
    );
    assert_eq!(client.own_presence(), Some(OwnPresence::Online));
}

#[test]
fn without_busy_presence_on_the_server_dnd_shows_online_and_says_so() {
    let client = fake_client().with_busy_presence(false);
    let (core, session) = signed_in_core(&client);

    block_on(core.set_presence(&session, PresenceChoice::DoNotDisturb));

    assert_eq!(client.own_presence(), Some(OwnPresence::Online));
    let vm = core.my_presence().snapshot();
    assert!(vm.busy_unsupported);
    assert!(vm.do_not_disturb(), "Photon is still silenced");
}

#[test]
fn a_refused_presence_says_why() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    client.fail_always(elementium_client::fake::Operation::SetPresence, "down");

    block_on(core.set_presence(&session, PresenceChoice::Invisible));

    let vm = core.my_presence().snapshot();
    assert!(!vm.saving);
    assert!(vm.failure.is_some(), "the failure is kept to show");
}
