//! Signing in through the iced window, over the real core and its in-memory back-end.

mod support;

use photon_client::fake::Operation;
use photon_iced::shell::Message;
use support::{USER, click, client, fill, find_server, shell, shows};

#[test]
fn a_signed_out_window_asks_for_an_account() {
    let mut shell = shell(client());
    assert!(shows(&shell, "User ID or server"));
    assert!(!shows(&shell, "Password"), "the server is not known yet");
    find_server(&mut shell);

    for label in [
        "Sign in to example.org",
        "Username",
        "Password",
        "Sign in",
        "Sign in with SSO",
        "Create an account",
        "Use another server",
    ] {
        assert!(shows(&shell, label), "the window does not show {label:?}");
    }
}

#[test]
fn the_form_stands_alone_until_somebody_is_signed_in() {
    let mut shell = shell(client());
    for label in ["Hide rooms", "Home", "Pick a room.", "Not in a call."] {
        assert!(!shows(&shell, label), "{label:?} shows with nobody signed in");
    }
    assert!(shows(&shell, "Settings"), "a proxy cannot be set");

    support::sign_in(&mut shell);

    assert!(shows(&shell, "Hide rooms") && shows(&shell, "Pick a room."));
}

#[test]
fn the_right_password_signs_in_and_names_the_account() {
    let mut shell = shell(client());
    support::sign_in(&mut shell);

    assert!(
        !shows(&shell, &format!("Signed in as {USER}")),
        "the account takes a line of its own over the window"
    );
    click(&mut shell, "Settings");
    assert!(
        shows(&shell, USER),
        "Settings does not say who is signed in"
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
    find_server(&mut shell);
    click(&mut shell, "Sign in with SSO");

    click(&mut shell, "Settings");
    assert!(
        shows(&shell, "@oauth:example.org"),
        "the window does not say who signed in through single sign-on"
    );
}

#[test]
fn a_failed_single_sign_on_says_so_and_offers_the_form_again() {
    let client = client();
    client.fail_next(Operation::SignInOauth, "browser closed");
    let mut shell = shell(client);
    find_server(&mut shell);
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

#[test]
fn a_single_sign_on_waiting_on_the_browser_can_be_cancelled() {
    let mut shell = shell(client());
    // The browser step has started but not ended: the task is not run.
    let _pending = shell.update(Message::SubmitSso);

    assert!(
        shows(&shell, "Cancel"),
        "nothing offers to stop the wait on the browser"
    );
    assert!(
        !shows(&shell, "Sign in with SSO"),
        "the form is still offered while the browser step runs"
    );
}

#[test]
fn the_cancel_button_is_gone_once_the_sign_in_ends() {
    let mut shell = shell(client());
    find_server(&mut shell);
    click(&mut shell, "Sign in with SSO");

    assert!(
        !shows(&shell, "Cancel"),
        "the window still offers to cancel a finished sign-in"
    );
}

#[test]
fn tab_walks_the_form_to_the_sign_in_buttons_and_enter_presses_them() {
    use support::keyboard::{Key, Keyboard};

    let mut shell = shell(client());
    find_server(&mut shell);
    let mut keys = Keyboard::new();
    for _ in 0..3 {
        let _ = keys.press(shell.view(), Key::Tab);
    }
    assert_eq!(
        keys.press(shell.view(), Key::Enter),
        vec![Message::SubmitSignIn],
        "the third Tab stop is not the Sign in button"
    );

    let _ = keys.press(shell.view(), Key::Tab);
    assert_eq!(
        keys.press(shell.view(), Key::Space),
        vec![Message::SubmitSso],
        "the fourth Tab stop is not the single sign-on button"
    );
}
