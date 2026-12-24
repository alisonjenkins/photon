//! The account's notification rules on the notifications page (spec 021 R7), over the fake
//! client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::account_notify::AccountNotifyApi;
use photon_api::room_notify::NotifyMode;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::settings::{Control, Edit, SettingsApi, SettingsEditError};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use support::{block_on, fake_client, fake_core, fresh_signed_in};

fn signed_in() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    (core, session, client)
}

/// The fake cannot wait for a change, so the work ends once everything is saved and read.
fn work(core: &FakeCore, session: &Session<SignedIn>) {
    if let Some(work) = core.poll_account_notify(session) {
        block_on(work);
    }
}

fn edit(core: &FakeCore, row: &str, edit: Edit) {
    core.edit_setting("notifications", row, edit)
        .expect("the page takes the edit");
}

fn control(core: &FakeCore, row: &str) -> Option<Control> {
    let settings = core.settings().snapshot();
    let page = settings.pages.iter().find(|page| page.info.id == "notifications");
    let rows = &page.expect("the page is there").rows;
    let row = rows.iter().find(|candidate| candidate.id == row);
    row.map(|row| row.control.clone())
}

fn picked(core: &FakeCore, row: &str) -> usize {
    match control(core, row) {
        Some(Control::Choice { selected, .. }) => selected,
        other => panic!("not a choice: {other:?}"),
    }
}

fn keywords(core: &FakeCore) -> String {
    match control(core, "account-keywords") {
        Some(Control::Text { value, .. }) => value,
        other => panic!("not a text field: {other:?}"),
    }
}

#[test]
fn the_rows_come_with_the_account_and_go_with_it() {
    let (core, session, _) = signed_in();
    let choose = Edit::Choose(1);
    assert!(matches!(
        core.edit_setting("notifications", "account-direct", choose),
        Err(SettingsEditError::UnknownRow { .. })
    ));
    work(&core, &session);
    assert_eq!(picked(&core, "account-direct"), 0);
    assert_eq!(picked(&core, "account-groups"), 0);
    assert!(control(&core, "desktop").is_some(), "the page lost its own row");
    assert!(core.poll_account_notify(&session).is_none(), "nothing to do");

    drop(block_on(core.sign_out(session)));
    assert_eq!(control(&core, "account-direct"), None);
    assert!(control(&core, "desktop").is_some());
}

#[test]
fn a_choice_shows_at_once_and_is_saved_for_its_kind_of_room() {
    let (core, session, client) = signed_in();
    work(&core, &session);
    edit(&core, "account-groups", Edit::Choose(1));
    assert_eq!(picked(&core, "account-groups"), 1, "it waits for the server");
    assert_eq!(client.account_notify().groups, Some(NotifyMode::All));

    work(&core, &session);
    assert_eq!(client.account_notify().groups, Some(NotifyMode::Mentions));
    assert_eq!(client.account_notify().direct, Some(NotifyMode::All));
    assert_eq!(picked(&core, "account-groups"), 1);
}

#[test]
fn mentions_of_everyone_can_be_turned_off_and_on() {
    let (core, session, client) = signed_in();
    work(&core, &session);
    assert_eq!(control(&core, "account-everyone"), Some(Control::Toggle(true)));
    for on in [false, true] {
        edit(&core, "account-everyone", Edit::Toggle(on));
        assert_eq!(control(&core, "account-everyone"), Some(Control::Toggle(on)));
        work(&core, &session);
        assert_eq!(client.account_notify().everyone, Some(on));
    }
    edit(&core, "account-everyone", Edit::Toggle(true));
    assert!(core.poll_account_notify(&session).is_none(), "nothing to save");
}

#[test]
fn keywords_are_added_and_removed_as_the_text_says() {
    let (core, session, client) = signed_in();
    work(&core, &session);
    let write = |text: &str| edit(&core, "account-keywords", Edit::Text(text.to_owned()));
    write(" photon ,lunch,, photon");
    // Another edit before the first is saved starts from what it shows.
    write("lunch, on call");
    assert_eq!(keywords(&core), "lunch, on call");
    work(&core, &session);
    assert_eq!(client.account_notify().keywords, ["lunch", "on call"]);

    write("");
    work(&core, &session);
    assert_eq!(client.account_notify().keywords, Vec::<String>::new());
}

#[test]
fn a_refused_change_goes_back_and_says_so_until_the_next() {
    let (core, session, client) = signed_in();
    work(&core, &session);
    client.fail_next(Operation::ChangeAccountNotify, "no");
    edit(&core, "account-direct", Edit::Choose(1));
    work(&core, &session);
    assert_eq!(picked(&core, "account-direct"), 0);
    assert!(control(&core, "account-failed").is_some());

    edit(&core, "account-direct", Edit::Choose(1));
    assert_eq!(control(&core, "account-failed"), None);
    work(&core, &session);
    assert_eq!(client.account_notify().direct, Some(NotifyMode::Mentions));
}

#[test]
fn an_edit_the_row_does_not_offer_is_refused() {
    let (core, session, _) = signed_in();
    work(&core, &session);
    for (row, edit) in [
        ("account-direct", Edit::Choose(2)),
        ("account-keywords", Edit::Toggle(true)),
    ] {
        assert!(core.edit_setting("notifications", row, edit).is_err());
    }
    assert!(core.poll_account_notify(&session).is_none(), "nothing to save");
}
