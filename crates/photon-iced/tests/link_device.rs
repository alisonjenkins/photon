//! Signing another device in with a QR code in the iced window (parity row A6), over the real
//! core and its in-memory back-end.
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use iced::Task;
use iced::futures::StreamExt;
use iced_test::runtime::task;
use photon_client::fake::{FakeClient, LINK_PAGE};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::link_device::LinkMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::{LINK_NOT_OPENED, Message, Shell};
use support::{click, client, send, settle_shows, shell_with_port, shows};

/// Run `task` beside the test, as the window would: it waits for the phone.
fn beside(task: Task<Message>) -> JoinHandle<()> {
    let steps = task::into_stream(task).expect("something to run");
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().expect("a runtime");
        runtime.block_on(steps.for_each(|_| async {}));
    })
}

fn start(client: &FakeClient) -> (Shell<FakeCore>, JoinHandle<()>) {
    let (mut shell, _) = shell_with_port(client.clone());
    support::sign_in(&mut shell);
    let task = shell.update(Message::LinkDevice(LinkMsg::Start));
    let linking = beside(task);
    settle_shows(
        &mut shell,
        "On the new device, choose to sign in with a QR code, and scan this one.",
    );
    (shell, linking)
}

/// The user allows the phone on the page, once the phone waits for that.
fn allow(client: &FakeClient) {
    while !client.allow_link_phone() {
        std::thread::yield_now();
    }
}

fn type_digits(shell: &mut Shell<FakeCore>, digits: &str) {
    settle_shows(shell, "Type the two digits the new device shows.");
    let typed = LinkMsg::Digits(digits.to_owned());
    send(shell, Message::LinkDevice(typed));
    click(shell, "Go on");
}

#[test]
fn a_phone_is_linked_from_the_card() {
    let client = client();
    let (mut shell, linking) = start(&client);
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let pages = Arc::clone(&opened);
    shell = shell.with_link_opener(Arc::new(move |page: &str| {
        pages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(page.to_owned());
        Ok(())
    }));
    assert!(client.scan_link_code(), "no code to scan");
    type_digits(&mut shell, "07");
    settle_shows(&mut shell, "Open the page");
    click(&mut shell, "Open the page");
    assert!(shows(&shell, "Open the page again"));
    allow(&client);
    settle_shows(
        &mut shell,
        "The new device is signed in and verified. It can read your encrypted messages.",
    );
    linking.join().expect("no panic");
    let pages = opened.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*pages, [LINK_PAGE]);
    drop(pages);
    click(&mut shell, "Done");
    assert!(!shows(&shell, "Link another device"), "the card stayed");
}

#[test]
fn wrong_digits_offer_a_new_code() {
    let client = client();
    let (mut shell, linking) = start(&client);
    assert!(client.scan_link_code(), "no code to scan");
    type_digits(&mut shell, "99");
    settle_shows(&mut shell, "Show a new code");
    linking.join().expect("no panic");
}

#[test]
fn a_page_that_does_not_open_is_said() {
    let client = client();
    let (mut shell, linking) = start(&client);
    shell = shell.with_link_opener(Arc::new(|_: &str| Err(std::io::Error::other("no browser"))));
    assert!(client.scan_link_code(), "no code to scan");
    type_digits(&mut shell, "07");
    settle_shows(&mut shell, "Open the page");
    click(&mut shell, "Open the page");
    assert!(shows(&shell, LINK_NOT_OPENED));
    // The page can still be opened by hand.
    allow(&client);
    settle_shows(&mut shell, "Done");
    linking.join().expect("no panic");
}

#[test]
fn escape_closes_the_card_and_gives_up() {
    let client = client();
    let (mut shell, linking) = start(&client);
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Link another device"), "the card stayed");
    linking.join().expect("the linking ended");
    assert!(!client.scan_link_code(), "the code still works");
}

#[test]
fn the_account_settings_open_the_card() {
    let (mut shell, _) = shell_with_port(client().without_link_device());
    support::sign_in(&mut shell);
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    let edit = SettingsMsg::Edit {
        page: "account",
        row: "link-device",
        edit: photon_api::settings::Edit::Action("link-device"),
    };
    send(&mut shell, Message::Settings(edit));
    assert!(shows(
        &shell,
        "Your server does not sign devices in with a QR code. Sign in on the other device with your account instead."
    ));
    assert!(!shows(&shell, "Show a new code"));
}
