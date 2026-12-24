//! The homeserver's own account page (parity row A7), from the settings' account page.

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::server_page::ServerPageFailed;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::LINK_NOT_OPENED;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use support::client;
use support::send;
use support::shell_with_port;
use support::shows;

type Pages = Arc<Mutex<Vec<String>>>;

/// The settings, open at the account page, and the pages the browser was sent to.
fn settings(client: FakeClient, browser: bool) -> (Shell<FakeCore>, Pages) {
    let pages = Pages::default();
    let record = Arc::clone(&pages);
    let (shell, _) = shell_with_port(client);
    let mut shell = shell.with_link_opener(Arc::new(move |page: &str| {
        record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(page.to_owned());
        if browser {
            Ok(())
        } else {
            Err(std::io::Error::other("no browser"))
        }
    }));
    support::sign_in(&mut shell);
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    (shell, pages)
}

fn press(shell: &mut Shell<FakeCore>, row: &'static str, action: &'static str) {
    let edit = SettingsMsg::Edit {
        page: "account",
        row,
        edit: photon_api::settings::Edit::Action(action),
    };
    send(shell, Message::Settings(edit));
    send(shell, Message::CoreChanged);
}

fn opened(pages: &Pages) -> Vec<String> {
    pages.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn with_page() -> FakeClient {
    client().with_server_page("https://account.example.org/")
}

#[test]
fn the_buttons_open_the_servers_page_in_the_browser() {
    let (mut shell, pages) = settings(with_page(), true);
    assert!(shows(&shell, "Password and email"));
    assert!(shows(&shell, "Close your account"));
    press(&mut shell, "server-page", "open-server-page");
    press(&mut shell, "close-account", "open-close-account");
    assert_eq!(
        opened(&pages),
        [
            "https://account.example.org/?action=org.matrix.profile",
            "https://account.example.org/?action=org.matrix.account_deactivate",
        ]
    );
    assert!(shows(&shell, "Close settings"), "the settings went too");
}

#[test]
fn a_server_without_a_page_is_said_in_the_settings() {
    let (mut shell, pages) = settings(client(), true);
    press(&mut shell, "server-page", "open-server-page");
    assert!(shows(&shell, ServerPageFailed::NoPage.message()));
    assert!(opened(&pages).is_empty());
}

#[test]
fn a_browser_that_does_not_open_is_said_in_the_settings() {
    let (mut shell, _) = settings(with_page(), false);
    press(&mut shell, "close-account", "open-close-account");
    assert!(shows(&shell, LINK_NOT_OPENED));
}
