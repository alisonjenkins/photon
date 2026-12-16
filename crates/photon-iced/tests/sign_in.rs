//! Signing in through the iced window, over the real core and its in-memory back-end.

mod support;

use elementium_client::fake::Operation;
use photon_iced::shell::Message;
use photon_iced::sign_in::Field;
use support::{USER, click, client, fill, shell, shows};

#[test]
fn a_signed_out_window_asks_for_an_account() {
    let shell = shell(client());

    for label in [
        "Homeserver",
        "Username",
        "Password",
        "Sign in",
        "Sign in with SSO",
    ] {
        assert!(shows(&shell, label), "the window does not show {label:?}");
    }
}

#[test]
fn the_right_password_signs_in_and_names_the_account() {
    let mut shell = shell(client());
    support::sign_in(&mut shell);

    assert!(
        shows(&shell, &format!("Signed in as {USER}")),
        "the window does not say who is signed in"
    );
}

#[test]
fn a_wrong_password_says_why_and_offers_the_form_again() {
    let mut shell = shell(client());
    fill(&mut shell, "not the password");
    click(&mut shell, "Sign in");

    assert!(
        shows(&shell, "Sign in"),
        "the form is gone after a failed sign-in"
    );
    assert!(
        shows(&shell, "The username or password is wrong."),
        "the window does not say why the sign-in failed"
    );
}

#[test]
fn single_sign_on_signs_in_through_the_browser_and_names_the_account() {
    let mut shell = shell(client());
    let _ = shell.update(Message::SignIn(Field::Homeserver, "example.org".to_owned()));
    click(&mut shell, "Sign in with SSO");

    assert!(
        shows(&shell, "Signed in as @oauth:example.org"),
        "the window does not say who signed in through single sign-on"
    );
}

#[test]
fn a_failed_single_sign_on_says_so_and_offers_the_form_again() {
    let client = client();
    client.fail_next(Operation::SignInOauth, "browser closed");
    let mut shell = shell(client);
    click(&mut shell, "Sign in with SSO");

    assert!(
        shows(&shell, "Sign in with SSO"),
        "the form is gone after a failed single sign-on"
    );
    assert!(
        shows(
            &shell,
            "Signing in with single sign-on failed. The log has details."
        ),
        "the window does not say the single sign-on failed"
    );
}
