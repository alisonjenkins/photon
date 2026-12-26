//! With German chosen, the settings pages are in German. A test program of its own, because
//! the language holds for the whole program.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::settings::{Control, Edit, Page, Row, SettingsApi};
use photon_core::FakeCore;
use photon_core::settings::sections::language::speak_as_chosen;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};
use photon_text::Language;
use support::{fake_client, fake_core};

fn kept_in(storage: &Arc<dyn SettingsStorage>) -> SettingsService {
    SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {})
}

fn page(core: &FakeCore, id: &str) -> Page {
    let shown = core.settings().snapshot();
    let page = shown.pages.iter().find(|page| page.info.id == id);
    page.expect("the page is there").clone()
}

/// Every text of `row` that Photon wrote.
fn texts(row: &Row) -> Vec<&str> {
    let options = match &row.control {
        Control::Choice { options, .. } => options.as_slice(),
        _ => &[],
    };
    let words = options.iter().chain(&row.hint).chain([&row.label]);
    let buttons = row.actions.iter().map(|action| &action.label);
    words.chain(buttons).map(String::as_str).collect()
}

/// Every text of every page that Photon wrote.
fn all_texts(core: &FakeCore) -> Vec<String> {
    let shown = core.settings().snapshot();
    let pages = shown.pages.iter();
    pages
        .flat_map(|page| {
            let rows = page.rows.iter().flat_map(texts);
            rows.chain([page.info.title]).map(str::to_owned)
        })
        .collect()
}

/// Whether `text` needs no translation: a number, a name of a file format, or a language by
/// its own name.
fn needs_none(text: &str) -> bool {
    let words = text.chars().any(char::is_lowercase);
    !words || Language::ALL.into_iter().any(|language| language.own_name() == text)
}

/// What the first row of the appearance page lets the user change.
fn choice(core: &FakeCore) -> Control {
    let page = page(core, "appearance");
    let row = page.rows.first().expect("a first row");
    assert_eq!(row.id, "language");
    row.control.clone()
}

fn offered(selected: usize) -> Control {
    Control::Choice {
        options: ["Wie der Computer", "English", "Deutsch"]
            .map(str::to_owned)
            .to_vec(),
        selected,
    }
}

#[test]
fn the_settings_pages_are_all_german_once_german_is_chosen() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    // Nothing is chosen yet, so this core is in English.
    let english = fake_core(&fake_client()).with_settings(kept_in(&storage));
    let before = page(&english, "appearance");
    assert_eq!(before.info.title, "Appearance");

    // On a German computer the pages are in German.
    let settings = kept_in(&storage);
    speak_as_chosen(&settings, Some("de_DE.UTF-8"));
    let core = fake_core(&fake_client()).with_settings(settings);
    let after = page(&core, "appearance");
    assert_eq!(after.info.title, "Darstellung");
    let english = all_texts(&english);
    let left: Vec<String> = all_texts(&core)
        .into_iter()
        .filter(|text| english.contains(text))
        .filter(|text| photon_text::find(text).is_none() && !needs_none(text))
        .collect();
    assert_eq!(left, Vec::<String>::new(), "still in English");

    // The choice stands at the top, on the computer's language, and is kept.
    assert_eq!(choice(&core), offered(0));
    core.edit_setting("appearance", "language", Edit::Choose(1))
        .expect("English is offered");
    assert_eq!(choice(&core), offered(1));
    core.edit_setting("appearance", "language", Edit::Choose(9))
        .expect_err("there is no such language");

    let next = kept_in(&storage);
    speak_as_chosen(&next, Some("de_DE.UTF-8"));
    let next = fake_core(&fake_client()).with_settings(next);
    assert_eq!(choice(&next), offered(1));
}
