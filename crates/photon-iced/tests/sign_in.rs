//! Signing in through the iced window, over the real core and its in-memory back-end.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use elementium_client::fake::FakeClient;
use iced::futures::StreamExt;
use iced_test::runtime::{Action, Task, task};
use iced_test::simulator;
use photon_core::{Core, FakeCore, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_iced::sign_in::Field;

const USER: &str = "@alice:example.org";
const SECRET: &str = "correct horse battery staple";

fn shell() -> Shell<FakeCore> {
    let client = FakeClient::new().with_account(USER, SECRET);
    let (core, signed_out) = Core::new(FakePort::new(client));
    Shell::new(Arc::new(core), signed_out)
}

/// Run what `update` handed back to iced, feeding each message it yields back in, as the
/// iced runtime would.
fn run(shell: &mut Shell<FakeCore>, task: Task<Message>) {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let mut pending = vec![task];
    while let Some(task) = pending.pop() {
        let Some(stream) = task::into_stream(task) else {
            continue;
        };
        let actions: Vec<_> = runtime.block_on(stream.collect());
        for action in actions {
            if let Action::Output(message) = action {
                pending.push(shell.update(message));
            }
        }
    }
    // The core's wake hook is not installed in a test; deliver its wake by hand.
    let _ = shell.update(Message::CoreChanged);
}

fn fill(shell: &mut Shell<FakeCore>, password: &str) {
    for (field, text) in [
        (Field::Homeserver, "example.org"),
        (Field::Username, USER),
        (Field::Password, password),
    ] {
        let _ = shell.update(Message::SignIn(field, text.to_owned()));
    }
}

/// Press the window's "Sign in" button and return what it asked for.
fn press_sign_in(shell: &Shell<FakeCore>) -> Vec<Message> {
    let mut ui = simulator(shell.view());
    ui.click("Sign in")
        .expect("the signed-out window has a Sign in button");
    ui.into_messages().collect()
}

#[test]
fn a_signed_out_window_asks_for_an_account() {
    let shell = shell();
    let mut ui = simulator(shell.view());

    for label in ["Homeserver", "Username", "Password", "Sign in"] {
        assert!(ui.find(label).is_ok(), "the window does not show {label:?}");
    }
}

#[test]
fn the_right_password_signs_in_and_names_the_account() {
    let mut shell = shell();
    fill(&mut shell, SECRET);

    for message in press_sign_in(&shell) {
        let task = shell.update(message);
        run(&mut shell, task);
    }

    let mut ui = simulator(shell.view());
    assert!(
        ui.find(format!("Signed in as {USER}")).is_ok(),
        "the window does not say who is signed in"
    );
}

#[test]
fn a_wrong_password_says_why_and_offers_the_form_again() {
    let mut shell = shell();
    fill(&mut shell, "not the password");

    for message in press_sign_in(&shell) {
        let task = shell.update(message);
        run(&mut shell, task);
    }

    let mut ui = simulator(shell.view());
    assert!(
        ui.find("Sign in").is_ok(),
        "the form is gone after a failed sign-in"
    );
    assert!(
        ui.find("The username or password is wrong.").is_ok(),
        "the window does not say why the sign-in failed"
    );
}
