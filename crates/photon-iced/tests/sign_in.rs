//! Signing in through the iced window, over the real core and its in-memory back-end.

mod support;

use support::{USER, click, client, fill, shell, shows};

#[test]
fn a_signed_out_window_asks_for_an_account() {
    let shell = shell(client());

    for label in ["Homeserver", "Username", "Password", "Sign in"] {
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
