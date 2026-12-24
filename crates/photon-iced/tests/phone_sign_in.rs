//! Signing this window in with a phone (parity row A6), over the real core and the fake
//! client's phone.
#![allow(clippy::panic, clippy::expect_used)]

mod support;

use iced::futures::StreamExt as _;
use iced::futures::stream::BoxStream;
use iced_test::runtime::{Action, task};
use photon_client::FoundServer;
use photon_client::fake::{FakeClient, Operation, PHONE_CODE, PHONE_DIGITS};
use photon_core::FakeCore;
use photon_iced::phone_sign_in::PhoneSignInMsg;
use photon_iced::shell::{Message, Shell};
use support::{click, client, find_server, shell, shows};

type Running = BoxStream<'static, Message>;

/// Press the button, and keep what it started: it waits for the phone.
fn started(client: &FakeClient) -> (Shell<FakeCore>, Running) {
    let mut shell = shell(client.clone());
    find_server(&mut shell);
    assert!(shows(&shell, "Sign in with a phone"));
    let task = shell.update(Message::PhoneSignIn(PhoneSignInMsg::Start));
    let stream = task::into_stream(task).expect("the button started nothing");
    let messages = stream.filter_map(|action| async move {
        match action {
            Action::Output(message) => Some(message),
            _ => None,
        }
    });
    (shell, messages.boxed())
}

/// Run the sign-in until it waits, and hand its end to the window. Whether it ended.
fn go_on(shell: &mut Shell<FakeCore>, running: &mut Running) -> bool {
    let next = {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        running.poll_next_unpin(&mut cx)
    };
    let ended = match next {
        std::task::Poll::Ready(Some(message)) => {
            support::send(shell, message);
            true
        }
        std::task::Poll::Ready(None) => true,
        std::task::Poll::Pending => false,
    };
    support::send(shell, Message::CoreChanged);
    ended
}

fn type_digits(shell: &mut Shell<FakeCore>, digits: u8) {
    let typed = format!("{digits:02}");
    let _ = shell.update(Message::PhoneSignIn(PhoneSignInMsg::Digits(typed)));
    click(shell, "Go on");
}

/// A window that asks for the digits the phone shows.
fn scanned(client: &FakeClient) -> (Shell<FakeCore>, Running) {
    let (mut shell, mut running) = started(client);
    assert!(!go_on(&mut shell, &mut running));
    assert!(shows(&shell, "Sign in with your phone"));
    assert!(!shows(&shell, "Password"), "the form is still there");
    assert!(client.sign_in_phone_goes_on(), "there is no code to scan");
    assert!(!go_on(&mut shell, &mut running));
    assert!(shows(&shell, "Type the two digits your phone shows."));
    (shell, running)
}

#[test]
fn a_phone_signs_the_window_in() {
    let client = client();
    let (mut shell, mut running) = scanned(&client);
    type_digits(&mut shell, PHONE_DIGITS);
    assert!(shows(&shell, "Checking the digits…"));
    assert!(!go_on(&mut shell, &mut running));
    assert!(shows(&shell, "Now allow this sign-in on your phone."));
    assert!(shows(&shell, PHONE_CODE));
    assert!(client.sign_in_phone_goes_on(), "the phone is not asked");
    assert!(go_on(&mut shell, &mut running));
    assert!(shows(&shell, "Settings"), "nobody is signed in");
}

#[test]
fn wrong_digits_sign_nobody_in_and_the_phone_is_offered_again() {
    let client = client();
    let (mut shell, mut running) = scanned(&client);
    type_digits(&mut shell, PHONE_DIGITS.wrapping_add(1));
    assert!(go_on(&mut shell, &mut running));
    assert!(shows(
        &shell,
        "Those are not the digits your phone showed, so nobody was signed in. Try again with a new code."
    ));
    assert!(shows(&shell, "Sign in with a phone"));
}

#[test]
fn it_can_be_given_up_and_another_way_taken() {
    let client = client();
    let (mut shell, mut running) = scanned(&client);
    click(&mut shell, "Cancel");
    assert!(go_on(&mut shell, &mut running), "the sign-in goes on");
    assert!(shows(&shell, "Password"));
    assert!(!shows(&shell, "The sign-in was cancelled."));
    click(&mut shell, "Sign in with SSO");
    assert!(shows(&shell, "Settings"));
}

#[test]
fn a_failure_says_what_failed() {
    let client = client();
    client.fail_next(Operation::SignInPhone, "no answer");
    let (mut shell, mut running) = started(&client);
    assert!(go_on(&mut shell, &mut running));
    assert!(shows(
        &shell,
        "Signing in with a phone failed. The log has details."
    ));
}

#[test]
fn a_server_without_it_does_not_offer_it() {
    let server = FoundServer {
        homeserver: "https://matrix.example.org/".to_owned(),
        password: true,
        sso: true,
        sign_up: false,
        phone: false,
    };
    let mut shell = shell(client().with_server(server));
    find_server(&mut shell);
    assert!(shows(&shell, "Sign in with SSO"));
    assert!(!shows(&shell, "Sign in with a phone"));
}
