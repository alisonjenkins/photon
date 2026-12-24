//! A picture of the user's own behind the panels, through the settings page (spec 021, B132).
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use photon_api::settings::{Edit, Row, SettingsApi};
use photon_core::Core;
use photon_core::background::{BackgroundError, BackgroundFiles, OnChosen, OnLoaded};
use photon_core::picture::DynamicImage;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};

/// The user picks `next`; anything not named `*.png` is no picture.
#[derive(Default)]
struct Desktop {
    next: Mutex<Option<PathBuf>>,
    /// Holds what was read back while set.
    waiting: Mutex<Option<Vec<OnLoaded>>>,
}

impl BackgroundFiles for Desktop {
    fn choose(&self, chosen: OnChosen) {
        let next = self.next.lock().unwrap().clone();
        chosen(Ok(next));
    }

    fn load(&self, file: PathBuf, loaded: OnLoaded) {
        if let Some(waiting) = &mut *self.waiting.lock().unwrap() {
            waiting.push(loaded);
        } else if file.extension().is_some_and(|kind| kind == "png") {
            loaded(Ok(DynamicImage::new_rgb8(4, 3)));
        } else {
            loaded(Err(BackgroundError::NotAPicture));
        }
    }
}

fn storage() -> Arc<dyn SettingsStorage> {
    Arc::new(MemoryStorage::default())
}

fn use_files(core: &Core<()>, desktop: &Arc<Desktop>) {
    let files: Arc<dyn BackgroundFiles> = desktop.clone();
    core.use_background_files(&files);
}

fn core(storage: &Arc<dyn SettingsStorage>) -> Core<()> {
    let settings = SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {});
    Core::new(()).0.with_settings(settings)
}

fn row(core: &Core<()>) -> Option<Row> {
    let vm = core.settings().snapshot();
    let page = vm.pages.iter().find(|page| page.info.id == "appearance")?;
    page.rows.iter().find(|row| row.id == "background").cloned()
}

fn hint(core: &Core<()>) -> String {
    row(core).expect("the row").hint.expect("a hint")
}

/// The size of the picture shown.
fn shown(core: &Core<()>) -> Option<(u32, u32)> {
    let background = core.background().snapshot();
    background
        .as_ref()
        .as_ref()
        .map(|shown| (shown.width, shown.height))
}

fn press(core: &Core<()>, action: &'static str) {
    core.edit_setting("appearance", "background", Edit::Action(action))
        .expect("the press");
}

fn pick(core: &Core<()>, desktop: &Desktop, file: &str) {
    *desktop.next.lock().unwrap() = Some(PathBuf::from(file));
    press(core, "choose-background");
}

const SKY: &str = "The night sky. A picture of yours can show instead.";
const LAKE: &str = "Shows lake.png, darkened so text stays readable.";

#[test]
fn without_a_way_to_choose_files_there_is_no_row() {
    let core = core(&storage());
    assert!(row(&core).is_none());
    let press = Edit::Action("choose-background");
    assert!(
        core.edit_setting("appearance", "background", press)
            .is_err()
    );
}

#[test]
fn a_chosen_picture_shows_at_once_and_after_a_restart_until_the_sky_is_back() {
    let storage = storage();
    let desktop = Arc::new(Desktop::default());
    let first = core(&storage);
    use_files(&first, &desktop);
    assert_eq!((hint(&first).as_str(), shown(&first)), (SKY, None));

    pick(&first, &desktop, "/pictures/lake.png");
    assert_eq!((hint(&first).as_str(), shown(&first)), (LAKE, Some((4, 3))));

    let second = core(&storage);
    use_files(&second, &desktop);
    assert_eq!(
        (hint(&second).as_str(), shown(&second)),
        (LAKE, Some((4, 3)))
    );
    press(&second, "night-sky");
    assert_eq!((hint(&second).as_str(), shown(&second)), (SKY, None));
}

#[test]
fn a_file_that_is_no_picture_says_why_and_changes_nothing() {
    let desktop = Arc::new(Desktop::default());
    let core = core(&storage());
    use_files(&core, &desktop);
    pick(&core, &desktop, "/pictures/lake.png");
    pick(&core, &desktop, "/notes/words.txt");
    assert_eq!(hint(&core), BackgroundError::NotAPicture.to_string());
    assert_eq!(shown(&core), Some((4, 3)));

    // Closing the chooser says that the reason has been read.
    *desktop.next.lock().unwrap() = None;
    press(&core, "choose-background");
    assert_eq!(hint(&core), LAKE);
}

#[test]
fn the_sky_chosen_while_a_picture_is_read_stays() {
    let desktop = Arc::new(Desktop::default());
    let core = core(&storage());
    use_files(&core, &desktop);
    *desktop.waiting.lock().unwrap() = Some(Vec::new());
    pick(&core, &desktop, "/pictures/lake.png");
    press(&core, "night-sky");

    let waiting = desktop.waiting.lock().unwrap().take().unwrap();
    for loaded in waiting {
        loaded(Ok(DynamicImage::new_rgb8(4, 3)));
    }
    assert_eq!((hint(&core).as_str(), shown(&core)), (SKY, None));
}
