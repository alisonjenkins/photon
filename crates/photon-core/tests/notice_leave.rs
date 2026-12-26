//! The row that says whether a browser lets Photon show notifications.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;

use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_core::FakeCore;
use photon_core::notice_leave::Leave;
use photon_core::notice_leave::NoticeLeave;
use support::fake_client;
use support::fake_core;

const PAGE: &str = "notifications";
const ROW: &str = "browser-leave";

/// A browser that gives its user's answer when asked.
struct Browser {
    now: Mutex<Leave>,
    answer: Leave,
}

impl NoticeLeave for Browser {
    fn now(&self) -> Leave {
        *self.now.lock().expect("leave lock")
    }

    fn ask(&self, answered: Box<dyn FnOnce() + Send>) {
        *self.now.lock().expect("leave lock") = self.answer;
        answered();
    }
}

fn browser(core: &FakeCore, answer: Leave) -> Arc<Browser> {
    let browser = Arc::new(Browser {
        now: Mutex::new(Leave::NotAsked),
        answer,
    });
    core.use_notice_leave(browser.clone());
    browser
}

/// The row's label and the buttons it has.
fn row(core: &FakeCore) -> Option<(String, Vec<&'static str>)> {
    let shown = core.settings().snapshot();
    let page = shown.pages.iter().find(|page| page.info.id == PAGE)?;
    let row = page.rows.iter().find(|row| row.id == ROW)?;
    let buttons = row.actions.iter().map(|action| action.id).collect();
    Some((row.label.clone(), buttons))
}

fn ask(core: &FakeCore) {
    let (_, buttons) = row(core).expect("there is a row");
    let ask = buttons.first().expect("it can ask");
    core.edit_setting(PAGE, ROW, Edit::Action(ask))
        .expect("it asks");
}

#[test]
fn a_desktop_needs_no_leave() {
    let core = fake_core(&fake_client());
    core.settings_opened();
    assert_eq!(row(&core), None);
    assert!(core.edit_setting(PAGE, ROW, Edit::Action("browser-leave-ask")).is_err());
}

#[test]
fn the_row_goes_once_the_user_allowed_it() {
    let core = fake_core(&fake_client());
    let _browser = browser(&core, Leave::Given);
    ask(&core);
    assert_eq!(row(&core), None);
}

#[test]
fn a_no_is_said_until_the_user_changes_it_in_the_browser() {
    let core = fake_core(&fake_client());
    let browser = browser(&core, Leave::Refused);
    ask(&core);
    let (label, buttons) = row(&core).expect("it says so");
    assert_eq!(label, "Your browser blocks Photon's notifications");
    assert!(buttons.is_empty(), "a page cannot ask twice");
    *browser.now.lock().expect("leave lock") = Leave::Given;
    core.settings_opened();
    assert_eq!(row(&core), None);
}
