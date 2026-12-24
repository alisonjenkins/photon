//! Finding the homeserver from a user ID or its name before signing in (spec 021 A5), over the
//! real core and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_client::FoundServer;
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_iced::shell::{Message, Shell};
use photon_iced::sign_in::Field;
use support::{USER, click, client, shell, shows};

fn only_password() -> FoundServer {
    FoundServer {
        homeserver: "https://matrix.example.org/".to_owned(),
        password: true,
        sso: false,
        sign_up: false,
        phone: false,
    }
}

/// Type `typed` in the window of a signed-out `client`, and continue.
fn looking_for(client: FakeClient, typed: &str) -> Shell<FakeCore> {
    let mut shell = shell(client);
    let _ = shell.update(Message::SignIn(Field::Homeserver, typed.to_owned()));
    click(&mut shell, "Continue");
    shell
}

#[test]
fn a_user_id_finds_its_server_and_only_the_password_is_left_to_type() {
    let mut shell = looking_for(client().with_server(only_password()), USER);
    assert!(shows(&shell, "Sign in to example.org"));
    let _ = shell.update(Message::SignIn(Field::Password, support::SECRET.to_owned()));
    click(&mut shell, "Sign in");
    assert!(
        shows(&shell, "Settings"),
        "the user ID was not carried over"
    );
}

#[test]
fn only_the_ways_the_server_offers_are_shown() {
    let shell = looking_for(client().with_server(only_password()), "example.org");
    assert!(shows(&shell, "Password"));
    assert!(!shows(&shell, "Sign in with SSO"));
    assert!(!shows(&shell, "Create an account"));

    let page = FoundServer {
        password: false,
        sso: true,
        sign_up: true,
        ..only_password()
    };
    let shell = looking_for(client().with_server(page), "example.org");
    assert!(!shows(&shell, "Password"));
    assert!(shows(&shell, "Sign in with SSO"));
    assert!(shows(&shell, "Create an account"));
}

#[test]
fn a_server_photon_cannot_sign_in_to_says_so() {
    let closed = FoundServer {
        password: false,
        ..only_password()
    };
    let shell = looking_for(client().with_server(closed), "example.org");
    assert!(shows(
        &shell,
        "example.org has no way to sign in that Photon can use."
    ));
    assert!(shows(&shell, "Continue"));
}

#[test]
fn a_server_that_does_not_answer_can_be_tried_again() {
    let client = client();
    client.fail_next(Operation::FindServer, "offline");
    let mut shell = looking_for(client, "example.org");
    assert!(shows(
        &shell,
        "No Matrix server answers at example.org. Check the name and your connection."
    ));
    click(&mut shell, "Continue");
    assert!(shows(&shell, "Sign in to example.org"));
}

#[test]
fn a_typing_slip_is_named_without_asking_any_server() {
    let shell = looking_for(client(), "@ali");
    assert!(shows(
        &shell,
        "Type a user ID such as @you:example.org, or a server such as example.org."
    ));
}

#[test]
fn another_server_can_be_chosen() {
    let mut shell = looking_for(client(), "example.org");
    click(&mut shell, "Use another server");
    assert!(shows(&shell, "User ID or server"));
    assert!(!shows(&shell, "Password"));
}

#[test]
fn a_new_account_is_made_on_the_servers_own_page() {
    let mut shell = looking_for(client(), "example.org");
    click(&mut shell, "Create an account");
    assert!(
        shows(&shell, "Settings"),
        "the new account is not signed in"
    );
}

#[test]
fn the_server_of_the_last_sign_in_is_offered_again() {
    let client = client().with_last_homeserver("https://matrix.example.org/");
    let mut shell = shell(client);
    assert!(shows(&shell, "matrix.example.org"));
    click(&mut shell, "Continue");
    assert!(shows(&shell, "Sign in to matrix.example.org"));
}

#[test]
fn an_offered_server_can_be_replaced_and_stays_replaced() {
    let mut shell = shell(client().with_last_homeserver("https://matrix.example.org/"));
    let _ = shell.update(Message::SignIn(Field::Homeserver, String::new()));
    assert!(!shows(&shell, "matrix.example.org"));
    let _ = shell.update(Message::SignIn(Field::Homeserver, "other.org".to_owned()));
    click(&mut shell, "Continue");
    assert!(shows(&shell, "Sign in to other.org"));
}

#[test]
fn nothing_is_offered_before_the_first_sign_in() {
    let mut shell = shell(client());
    assert_eq!(shell.gui().sign_in_area().typed_server(), "");
}
