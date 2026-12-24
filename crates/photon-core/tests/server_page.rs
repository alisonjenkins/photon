//! The homeserver's own account page (parity row A7), over the fake client.
#![cfg(feature = "fake")]

mod support;

use photon_api::server_page::ServerPage;
use photon_api::server_page::ServerPageApi;
use photon_api::server_page::ServerPageFailed;
use photon_client::fake::Operation;
use support::block_on;
use support::fake_client;
use support::signed_in_core;

const PAGE: &str = "https://account.example.org/";

#[test]
fn each_page_is_the_servers_own() {
    let (core, session) = signed_in_core(&fake_client().with_server_page(PAGE));
    for (what, page) in [
        (
            ServerPage::Details,
            "https://account.example.org/?action=org.matrix.profile",
        ),
        (
            ServerPage::CloseAccount,
            "https://account.example.org/?action=org.matrix.account_deactivate",
        ),
    ] {
        let found = block_on(core.server_page(&session, what));
        assert_eq!(found.as_deref(), Ok(page));
    }
}

#[test]
fn no_page_and_no_answer_are_told_apart() {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    let ask = || block_on(core.server_page(&session, ServerPage::Details));
    assert_eq!(ask(), Err(ServerPageFailed::NoPage));
    client.fail_next(Operation::ServerPage, "down");
    assert_eq!(ask(), Err(ServerPageFailed::Unreachable));
}
