//! A shell that starts by restoring the saved session, as the bin does on a real account.

mod support;

use std::sync::Arc;

use photon_core::{Core, FakePort};
use photon_iced::shell::{Message, Shell};
use support::{client, fill, room, run, send, shell, shows};

const GENERAL: &str = "!general:example.org";

#[test]
fn a_saved_session_is_restored_at_start_and_lists_the_rooms() {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut first = shell(client.clone());
    support::sign_in(&mut first);

    let (core, signed_out) = Core::new(FakePort::new(client));
    let (mut restoring, task) = Shell::restoring(Arc::new(core), signed_out);
    run(&mut restoring, task);
    send(&mut restoring, Message::CoreChanged);

    assert!(
        shows(&restoring, "General"),
        "the restored session's rooms are not listed"
    );
}

#[test]
fn with_nothing_saved_the_sign_in_form_stays() {
    let (core, signed_out) = Core::new(FakePort::new(client()));
    let (mut restoring, task) = Shell::restoring(Arc::new(core), signed_out);
    run(&mut restoring, task);

    assert!(
        shows(&restoring, "Sign in"),
        "a failed restore must leave the form to sign in with"
    );
}

#[test]
fn a_sign_in_while_the_restore_runs_is_ignored() {
    let (core, signed_out) = Core::new(FakePort::new(client()));
    let (mut restoring, _restore) = Shell::restoring(Arc::new(core), signed_out);
    fill(&mut restoring, support::SECRET);

    let task = restoring.update(Message::SubmitSignIn);

    assert_eq!(
        task.units(),
        0,
        "the restore holds the session, so a second sign-in must not start"
    );
}
