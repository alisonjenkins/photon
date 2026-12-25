//! The page that lists downloaded models and deletes them, over models that are no files.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::SettingsApi;
use photon_core::FakeCore;
use photon_platform::captions::Captioner;
use photon_platform::captions::ModelPart;
use photon_platform::captions::PartWriter;
use photon_platform::fake::FakeCaptioner;
use photon_platform::fake::FakeTranslator;
use photon_platform::translator::Translator;
use support::fake_client;
use support::fake_core;

const PAGE: &str = "models";

fn page(core: &FakeCore) -> Option<Page> {
    let shown = core.settings().snapshot();
    shown.pages.iter().find(|page| page.info.id == PAGE).cloned()
}

/// The names of the rows, and what each says beside it.
fn rows(core: &FakeCore) -> Vec<(String, Option<String>)> {
    let page = page(core).expect("the page is there");
    let rows = page.rows.into_iter();
    rows.map(|row| (row.label, row.hint)).collect()
}

fn names(core: &FakeCore) -> Vec<String> {
    rows(core).into_iter().map(|(name, _)| name).collect()
}

/// The eight bytes of each part of a model come.
fn come(parts: Vec<ModelPart>, begin: impl Fn(&ModelPart) -> Result<Box<dyn PartWriter>, String>) {
    for part in parts {
        let mut writer = begin(&part).expect("there is room");
        writer.write(&[0; 8]).expect("there is room");
        writer.finish().expect("it is whole");
    }
}

#[test]
fn what_was_fetched_is_listed_and_deleted_and_can_be_fetched_again() {
    let core = fake_core(&fake_client());
    assert!(page(&core).is_none(), "nothing here downloads models");
    let (speech, translator) = (FakeCaptioner::without_model(8), FakeTranslator::without_model(8));
    core.use_speech_model(Arc::new(speech.clone()), None);
    core.use_translator(Arc::new(translator.clone()));
    assert_eq!(names(&core), ["Nothing is downloaded"]);

    come(speech.missing(), |part| speech.begin(part));
    come(translator.missing("de", "en"), |part| translator.begin(part));
    core.settings_opened();
    assert_eq!(names(&core), ["Speech to text", "Translation"]);
    let hints = rows(&core).into_iter().filter_map(|(_, hint)| hint);
    assert!(hints.into_iter().any(|hint| hint.starts_with("German.")));

    core.edit_setting(PAGE, "languages", Edit::Action("delete")).expect("it goes");
    assert_eq!(names(&core), ["Speech to text"]);
    assert_eq!(translator.missing("de", "en").len(), 1);
    core.edit_setting(PAGE, "speech", Edit::Action("delete")).expect("it goes");
    assert_eq!(names(&core), ["Nothing is downloaded"]);
    assert_eq!(speech.missing().len(), 1);
    assert!(core.edit_setting(PAGE, "speech", Edit::Toggle(true)).is_err());
}
