//! Letting nothing someone writes notify (spec 021 R7), over the fake client.
#![cfg(feature = "fake")]

mod support;

use photon_api::UserId;
use photon_api::account_notify::AccountNotifyApi;
use photon_api::account_notify::MutedVm;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::{USER, block_on, fake_client, fake_core, fresh_signed_in};

const EVE: &str = "@eve:example.org";

struct World {
    client: FakeClient,
    core: FakeCore,
}

impl World {
    /// Signed in, before the account's rules are read.
    fn new() -> (Self, Session<SignedIn>) {
        let client = fake_client();
        let core = fake_core(&client);
        let session = fresh_signed_in(&core);
        (Self { client, core }, session)
    }

    /// The fake cannot wait for a change, so the work ends once everything is saved and read.
    fn work(&self, session: &Session<SignedIn>) {
        if let Some(work) = self.core.poll_account_notify(session) {
            block_on(work);
        }
    }

    fn mute(&self, session: &Session<SignedIn>, user: &str, muted: bool) {
        self.core.mute_person(session, UserId::new(user), muted);
    }

    /// Whether Eve is muted, as the card shows it.
    fn muted(&self) -> Option<bool> {
        self.shown().mutes(&UserId::new(EVE))
    }

    fn shown(&self) -> MutedVm {
        self.core.muted_people().snapshot().as_ref().clone()
    }

    fn saved(&self) -> Vec<String> {
        self.client.account_notify().muted
    }
}

#[test]
fn someone_is_muted_and_heard_again() {
    let (world, session) = World::new();
    world.mute(&session, EVE, true);
    assert_eq!(world.muted(), None, "the rules are not read yet");

    world.work(&session);
    assert_eq!(world.muted(), Some(false));
    world.mute(&session, EVE, true);
    assert_eq!(world.muted(), Some(true), "it shows before it is saved");
    assert!(world.saved().is_empty());
    world.work(&session);
    assert_eq!(world.saved(), [EVE]);

    world.mute(&session, EVE, false);
    world.work(&session);
    assert_eq!(world.muted(), Some(false));
    assert!(world.saved().is_empty());
}

#[test]
fn a_refused_change_is_taken_back_and_said_until_the_next() {
    let (world, session) = World::new();
    world.work(&session);
    world
        .client
        .fail_next(Operation::ChangeAccountNotify, "the server is down");
    world.mute(&session, EVE, true);
    world.work(&session);
    assert_eq!(world.muted(), Some(false));
    assert_eq!(world.shown().failed, Some(UserId::new(EVE)));

    world.mute(&session, EVE, true);
    assert_eq!(world.shown().failed, None);
}

#[test]
fn nobody_mutes_themselves_and_the_list_goes_with_the_account() {
    let (world, session) = World::new();
    world.work(&session);
    world.mute(&session, USER, true);
    assert_eq!(world.shown().people.as_deref(), Some(&[][..]));

    drop(block_on(world.core.sign_out(session)));
    assert_eq!(world.shown(), MutedVm::default());
}
