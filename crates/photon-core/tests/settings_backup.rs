//! The settings saved to a file and taken from one, through the settings page (spec 021, B129).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use photon_api::settings::{Control, Edit, Row, SettingsApi};
use photon_core::Core;
use photon_core::settings::sections::backup::{OnRead, OnSaved, SettingsFileError, SettingsFiles};
use photon_core::settings::{FsStorage, SettingsService};

/// What was saved last is what the user chooses next.
#[derive(Default)]
struct Desktop {
    file: Mutex<Option<Vec<u8>>>,
    fails: bool,
    /// Presses the chooser has not answered.
    open: Mutex<Vec<OnRead>>,
    stays_open: bool,
}

impl SettingsFiles for Desktop {
    fn save(&self, name: &'static str, bytes: Vec<u8>, saved: OnSaved) {
        if self.fails {
            saved(Err(SettingsFileError::NotSaved));
            return;
        }
        *self.file.lock().unwrap() = Some(bytes);
        saved(Ok(PathBuf::from("/home/a/Downloads").join(name)));
    }

    fn choose(&self, read: OnRead) {
        if self.stays_open {
            self.open.lock().unwrap().push(read);
            return;
        }
        let file = self.file.lock().unwrap().clone();
        read(Ok(file));
    }
}

fn start(dir: &Path, desktop: &Arc<Desktop>) -> Core<()> {
    let settings = SettingsService::new(Arc::new(FsStorage), Some(dir.to_path_buf()), || ());
    let core = Core::new(()).0.with_settings(settings);
    let files: Arc<dyn SettingsFiles> = desktop.clone();
    core.use_settings_files(files);
    core
}

fn row(core: &Core<()>, id: &str) -> Row {
    let vm = core.settings().snapshot();
    let page = vm.pages.iter().find(|page| page.info.id == "backup");
    let page = page.expect("the page is there");
    let row = page.rows.iter().find(|row| row.id == id);
    row.expect("the row is there").clone()
}

fn hint(core: &Core<()>, id: &str) -> String {
    row(core, id).hint.unwrap_or_default()
}

#[test]
fn settings_saved_on_one_computer_hold_on_another_from_its_next_start() {
    let desktop = Arc::new(Desktop::default());
    let old = tempfile::tempdir().unwrap();
    let core = start(old.path(), &desktop);
    core.edit_setting("appearance", "compact", Edit::Toggle(true))
        .expect("kept");
    core.edit_setting("backup", "save", Edit::Action("save"))
        .expect("saved");
    assert_eq!(
        hint(&core, "save"),
        "Saved photon-settings.json to Downloads."
    );

    let new = tempfile::tempdir().unwrap();
    let core = start(new.path(), &desktop);
    core.edit_setting("backup", "load", Edit::Action("choose"))
        .expect("chosen");
    assert_eq!(
        hint(&core, "load"),
        "Quit Photon and start it again to use these settings."
    );
    assert!(!core.appearance().snapshot().compact);

    let core = start(new.path(), &desktop);
    assert!(core.appearance().snapshot().compact);
    core.edit_setting("appearance", "compact", Edit::Toggle(false))
        .expect("kept");
    let core = start(new.path(), &desktop);
    assert!(!core.appearance().snapshot().compact, "taken only once");
}

#[test]
fn a_file_that_is_no_settings_file_says_so_and_changes_nothing() {
    let desktop = Arc::new(Desktop::default());
    *desktop.file.lock().unwrap() = Some(b"a picture".to_vec());
    let dir = tempfile::tempdir().unwrap();
    let core = start(dir.path(), &desktop);
    core.edit_setting("backup", "load", Edit::Action("choose"))
        .expect("chosen");
    assert_eq!(
        hint(&core, "load"),
        "This is not a Photon settings file. Nothing was changed."
    );
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn closing_the_chooser_changes_nothing_and_it_opens_once_at_a_time() {
    let desktop = Arc::new(Desktop {
        stays_open: true,
        ..Desktop::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let core = start(dir.path(), &desktop);
    let before = row(&core, "load");
    for _ in 0..2 {
        core.edit_setting("backup", "load", Edit::Action("choose"))
            .expect("chosen");
    }
    let mut open = std::mem::take(&mut *desktop.open.lock().unwrap());
    assert_eq!(open.len(), 1);
    open.pop().unwrap()(Ok(None));
    assert_eq!(row(&core, "load"), before);
    core.edit_setting("backup", "load", Edit::Action("choose"))
        .expect("chosen");
    assert_eq!(desktop.open.lock().unwrap().len(), 1);
}

#[test]
fn a_file_that_could_not_be_saved_says_so() {
    let desktop = Arc::new(Desktop {
        fails: true,
        ..Desktop::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let core = start(dir.path(), &desktop);
    core.edit_setting("backup", "save", Edit::Action("save"))
        .expect("tried");
    assert_eq!(
        hint(&core, "save"),
        "The file could not be saved to Downloads."
    );
}

#[test]
fn a_platform_without_files_shows_no_page() {
    let core = Core::new(()).0;
    let vm = core.settings().snapshot();
    assert!(vm.pages.iter().all(|page| page.info.id != "backup"));
    assert!(
        core.edit_setting("backup", "save", Edit::Action("save"))
            .is_err()
    );
}

#[test]
fn privacy_and_call_choices_hold_on_another_computer() {
    // Each is set to what it is not at first.
    let choices = [
        ("privacy", "read_receipts", false),
        ("calls", "show-without-video", false),
        ("calls", "end-direct", true),
    ];
    let desktop = Arc::new(Desktop::default());
    let old = tempfile::tempdir().unwrap();
    let core = start(old.path(), &desktop);
    for (page, row, on) in choices {
        core.edit_setting(page, row, Edit::Toggle(on)).expect(row);
    }
    core.edit_setting("backup", "save", Edit::Action("save"))
        .expect("saved");

    let new = tempfile::tempdir().unwrap();
    start(new.path(), &desktop)
        .edit_setting("backup", "load", Edit::Action("choose"))
        .expect("chosen");
    let core = start(new.path(), &desktop);
    let vm = core.settings().snapshot();
    for (page, id, on) in choices {
        let page = vm.pages.iter().find(|shown| shown.info.id == page);
        let row = page.and_then(|page| page.rows.iter().find(|row| row.id == id));
        assert_eq!(row.expect(id).control, Control::Toggle(on), "{id}");
    }
}
