//! The account settings page, built by the core from its own session and encryption state,
//! with no Bevy: who is signed in, whether recovery is set up, and the buttons that ask a
//! frontend to open its recovery panel or sign-out card.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::accounts::AccountsApi;
use photon_api::contract::events::Recorder;
use photon_api::encryption::EncryptionApi;
use photon_api::events::{Event, EventSink, EventsApi, Surface};
use photon_api::server_page::ServerPage;
use photon_api::settings::{Control, Edit, Row, SettingsApi};
use photon_core::FakeCore;
use support::{USER, block_on, fake_client, fake_core, signed_in_core};

fn account_rows(core: &FakeCore) -> Vec<Row> {
    core.settings()
        .snapshot()
        .pages
        .iter()
        .find(|page| page.info.id == "account")
        .map(|page| page.rows.clone())
        .expect("the core shows an account page")
}

fn value_of(core: &FakeCore, row: &str) -> Control {
    account_rows(core)
        .into_iter()
        .find(|r| r.id == row)
        .map_or_else(|| panic!("the account page has a {row} row"), |r| r.control)
}

#[test]
fn a_signed_out_core_shows_no_user_and_has_not_checked_recovery() {
    let core = fake_core(&fake_client());
    assert_eq!(value_of(&core, "user"), Control::Value(String::new()));
    assert_eq!(
        value_of(&core, "recovery"),
        Control::Value("Checking…".to_owned())
    );
}

#[test]
fn signing_in_names_the_user_and_a_refresh_says_whether_recovery_is_set_up() {
    let (core, token) = signed_in_core(&fake_client());
    assert_eq!(value_of(&core, "user"), Control::Value(USER.to_owned()));

    block_on(core.refresh_encryption(&token));

    assert_eq!(
        value_of(&core, "recovery"),
        Control::Value("Not set up".to_owned())
    );
}

#[test]
fn the_account_buttons_ask_the_frontend_to_open_its_panels() {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);

    core.edit_setting("account", "recovery", Edit::Action("open-recovery"))
        .expect("the recovery button is the core's");
    core.edit_setting("account", "sign-out", Edit::Action("sign-out"))
        .expect("the sign-out button is the core's");
    core.edit_setting("account", "server-page", Edit::Action("open-server-page"))
        .expect("the server's page is the core's");
    core.edit_setting("account", "close-account", Edit::Action("open-close-account"))
        .expect("closing the account is the core's");

    assert_eq!(
        recorder.events(),
        vec![
            Event::Open(Surface::Recovery),
            Event::Open(Surface::SignOut),
            Event::OpenServerPage(ServerPage::Details),
            Event::OpenServerPage(ServerPage::CloseAccount),
        ]
    );
}

#[test]
fn the_other_accounts_have_a_row_once_they_are_read() {
    let core = fake_core(&fake_client());
    assert!(account_rows(&core).iter().all(|row| row.id != "accounts"));

    core.read_accounts();

    let rows = account_rows(&core);
    assert_eq!(rows.get(1).map(|row| &*row.id), Some("accounts"));
    let opened = photon_core::settings::sections::account::surface_of("open-accounts");
    assert_eq!(opened, Some(Surface::Accounts));
}
