//! Settings through `SettingsApi`, with no Bevy: a setting is loaded, edited and saved, and
//! what was saved is there for the next start.
#![allow(clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use elementium_observability_test::LogCapture;
use photon_api::settings::{Control, Edit, PageInfo, Row, SettingsApi, SettingsEditError};
use photon_core::Core;
use photon_core::settings::{
    Applied, FsStorage, MemoryStorage, Setting, SettingsPage, SettingsService, SettingsStorage,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Greeting {
    loud: bool,
    times: i64,
}

impl Default for Greeting {
    fn default() -> Self {
        Self {
            loud: false,
            times: 1,
        }
    }
}

impl Setting for Greeting {
    const KEY: &'static str = "greeting";
}

impl SettingsPage for Greeting {
    const PAGE: PageInfo = PageInfo {
        id: "greeting",
        title: "Greeting",
        order: 10,
    };

    fn rows(&self) -> Vec<Row> {
        vec![
            Row::toggle("loud", "Loud", self.loud),
            Row::number("times", "Times", self.times, 1..=5),
        ]
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            ("loud", Edit::Toggle(on)) => Applied::of(&mut self.loud, *on),
            ("times", Edit::Number(n)) => Applied::of(&mut self.times, *n),
            _ => Applied::NotMine,
        }
    }
}

fn core_over(storage: Arc<dyn SettingsStorage>, dir: &Path) -> Core<()> {
    let service = SettingsService::new(
        storage,
        Some(dir.to_path_buf()),
        photon_core::request_ui_wake,
    );
    service.register::<Greeting>();
    Core::new(()).0.with_settings(service)
}

fn memory_core() -> Core<()> {
    core_over(Arc::new(MemoryStorage::default()), Path::new("/data"))
}

fn rows_of<C: SettingsApi>(core: &C) -> Vec<Row> {
    core.settings()
        .snapshot()
        .pages
        .iter()
        .find(|page| page.info.id == "greeting")
        .map(|page| page.rows.clone())
        .unwrap_or_default()
}

fn first_control<C: SettingsApi>(core: &C) -> Option<Control> {
    rows_of(core).first().map(|row| row.control.clone())
}

#[test]
fn a_setting_is_loaded_edited_and_saved_through_the_api() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let core = core_over(Arc::new(FsStorage), dir.path());
    assert_eq!(first_control(&core), Some(Control::Toggle(false)));

    let before = core.settings().version();
    core.edit_setting("greeting", "loud", Edit::Toggle(true))
        .expect("edit applied");
    assert_eq!(first_control(&core), Some(Control::Toggle(true)));
    assert!(
        core.settings().version() > before,
        "the edit republished the pages"
    );

    let next_start = core_over(Arc::new(FsStorage), dir.path());
    assert_eq!(first_control(&next_start), Some(Control::Toggle(true)));
}

#[test]
fn an_unchanged_edit_neither_saves_nor_republishes() {
    let core = memory_core();
    let before = core.settings().version();
    core.edit_setting("greeting", "loud", Edit::Toggle(false))
        .expect("edit applied");
    assert_eq!(core.settings().version(), before);
}

#[test]
fn a_file_written_by_an_earlier_version_loads_unchanged() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    // The current on-disk format: one pretty JSON file per setting, named by its key. A field
    // added later (`times`) is missing and keeps its default.
    std::fs::write(
        dir.path().join("settings-greeting.json"),
        b"{\n  \"loud\": true\n}",
    )
    .expect("fixture written");
    let core = core_over(Arc::new(FsStorage), dir.path());
    let rows = rows_of(&core);
    assert_eq!(
        rows.first().map(|row| row.control.clone()),
        Some(Control::Toggle(true))
    );
    assert_eq!(
        rows.get(1).map(|row| row.control.clone()),
        Some(Control::Number {
            value: 1,
            min: 1,
            max: 5
        })
    );
}

#[test]
fn an_unreadable_file_leaves_the_defaults() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    std::fs::write(dir.path().join("settings-greeting.json"), b"not json").expect("written");
    let core = core_over(Arc::new(FsStorage), dir.path());
    assert_eq!(first_control(&core), Some(Control::Toggle(false)));
}

#[test]
fn an_edit_names_what_it_could_not_find() {
    let core = memory_core();
    assert_eq!(
        core.edit_setting("nowhere", "loud", Edit::Toggle(true)),
        Err(SettingsEditError::UnknownPage {
            page: "nowhere".to_owned()
        })
    );
    assert_eq!(
        core.edit_setting("greeting", "quiet", Edit::Toggle(true)),
        Err(SettingsEditError::UnknownRow {
            page: "greeting".to_owned(),
            row: "quiet".to_owned()
        })
    );
}

#[test]
fn an_edit_that_cannot_be_kept_says_so_and_still_shows() {
    struct Refusing;
    impl SettingsStorage for Refusing {
        fn read(&self, _: &Path) -> std::io::Result<Option<Vec<u8>>> {
            Ok(None)
        }
        fn write(&self, _: &Path, _: &[u8]) -> std::io::Result<()> {
            Err(std::io::Error::other("disk full"))
        }
    }
    let core = core_over(Arc::new(Refusing), Path::new("/data"));
    let result = core.edit_setting("greeting", "loud", Edit::Toggle(true));
    assert!(
        matches!(result, Err(SettingsEditError::Save { ref page, .. }) if page == "greeting"),
        "{result:?}"
    );
    assert_eq!(first_control(&core), Some(Control::Toggle(true)));
}

#[test]
fn an_edit_runs_inside_a_span_naming_the_page_and_row() {
    let capture = LogCapture::new();
    let core = memory_core();
    capture.run(|| {
        core.edit_setting("greeting", "loud", Edit::Toggle(true))
            .expect("edit applied");
    });
    let span = capture
        .find_span("settings.edit")
        .expect("a settings.edit span");
    assert_eq!(span.field("page"), Some("greeting"));
    assert_eq!(span.field("row"), Some("loud"));
}
