//! The user's own notification sounds, through the settings page (spec 021, B102).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::settings::{Edit, Row, SettingsApi};
use photon_api::sounds::SoundId;
use photon_core::Core;
use photon_core::settings::{FsStorage, SettingsService};
use photon_core::sounds::own::{OnChosen, OnLoaded, SoundFileError, SoundFiles};

/// The user picks `next`; anything not named `*.ogg` is no sound.
#[derive(Default)]
struct Desktop {
    next: Mutex<Option<PathBuf>>,
    /// Holds the answer back while set.
    waiting: Mutex<Option<Vec<OnChosen>>>,
    playing: Mutex<Vec<(SoundId, Option<PathBuf>)>>,
}

impl SoundFiles for Desktop {
    fn choose(&self, chosen: OnChosen) {
        if let Some(waiting) = &mut *self.waiting.lock().unwrap() {
            waiting.push(chosen);
            return;
        }
        let next = self.next.lock().unwrap().clone();
        chosen(Ok(next));
    }

    fn load(&self, sound: SoundId, file: PathBuf, loaded: OnLoaded) {
        if file.extension().is_some_and(|kind| kind == "ogg") {
            self.playing.lock().unwrap().push((sound, Some(file)));
            loaded(Ok(()));
        } else {
            loaded(Err(SoundFileError::NotASound));
        }
    }

    fn use_built_in(&self, sound: SoundId) {
        self.playing.lock().unwrap().push((sound, None));
    }
}

#[derive(Default)]
struct Heard(Mutex<Vec<SoundId>>);

impl EventSink for Heard {
    fn push(&self, event: Event) {
        if let Event::PlaySound { sound, .. } = event {
            self.0.lock().unwrap().push(sound);
        }
    }
}

fn core(dir: &Path) -> Core<()> {
    let settings = SettingsService::new(
        Arc::new(FsStorage),
        Some(dir.to_owned()),
        photon_core::request_ui_wake,
    );
    Core::new(()).0.with_settings(settings)
}

fn row(core: &Core<()>, id: &str) -> Option<Row> {
    let vm = core.settings().snapshot();
    let page = vm.pages.iter().find(|page| page.info.id == "sounds")?;
    page.rows.iter().find(|row| row.id == id).cloned()
}

fn shown(core: &Core<()>, id: &str) -> String {
    row(core, id).expect("the row").hint.expect("a hint")
}

const BUILT_IN: &str = "The built-in sound. A file of yours can play instead.";
const BELLS: &str = "Plays the first 3 seconds of bells.ogg.";

fn press(core: &Core<()>, row: &str, action: &'static str) {
    core.edit_setting("sounds", row, Edit::Action(action))
        .expect("the press");
}

#[test]
fn without_a_way_to_choose_files_there_are_no_rows() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    assert!(row(&core, "own-ring").is_none());
    assert!(
        core.edit_setting("sounds", "own-ring", Edit::Action("choose"))
            .is_err()
    );
}

#[test]
fn a_chosen_file_plays_shows_its_name_and_holds_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Arc::new(Desktop::default());
    let first = core(dir.path());
    first.use_sound_files(desktop.clone());
    assert_eq!(shown(&first, "own-ring"), BUILT_IN);

    let file = PathBuf::from("/music/bells.ogg");
    *desktop.next.lock().unwrap() = Some(file.clone());
    press(&first, "own-ring", "choose");
    assert_eq!(shown(&first, "own-ring"), BELLS);
    assert_eq!(shown(&first, "own-mention"), BUILT_IN);

    let desktop = Arc::new(Desktop::default());
    let second = core(dir.path());
    second.use_sound_files(desktop.clone());
    assert_eq!(shown(&second, "own-ring"), BELLS);
    press(&second, "own-ring", "built-in");
    assert_eq!(shown(&second, "own-ring"), BUILT_IN);
    assert_eq!(
        *desktop.playing.lock().unwrap(),
        [(SoundId::Ring, Some(file)), (SoundId::Ring, None)]
    );
}

#[test]
fn a_file_that_is_no_sound_changes_nothing_and_the_row_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Arc::new(Desktop::default());
    let core = core(dir.path());
    core.use_sound_files(desktop.clone());
    *desktop.next.lock().unwrap() = Some("/music/bells.ogg".into());
    press(&core, "own-mention", "choose");
    *desktop.next.lock().unwrap() = Some("/music/notes.txt".into());
    press(&core, "own-mention", "choose");

    assert_eq!(
        shown(&core, "own-mention"),
        SoundFileError::NotASound.to_string()
    );
    let playing = desktop.playing.lock().unwrap().clone();
    assert_eq!(
        playing,
        [(SoundId::Mention, Some("/music/bells.ogg".into()))]
    );

    // Closing the chooser leaves the choice alone, and the reason has been read by then.
    *desktop.next.lock().unwrap() = None;
    press(&core, "own-mention", "choose");
    assert_eq!(shown(&core, "own-mention"), BELLS);
}

#[test]
fn a_file_gone_since_the_last_start_is_said_and_stays_chosen() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings-own-sounds.json"),
        br#"{"mention":"/gone.wav"}"#,
    )
    .unwrap();
    let core = core(dir.path());
    core.use_sound_files(Arc::new(Desktop::default()));
    assert_eq!(
        shown(&core, "own-mention"),
        "gone.wav could not be read, so the built-in sound plays."
    );
    let kept = std::fs::read_to_string(dir.path().join("settings-own-sounds.json")).unwrap();
    assert!(kept.contains("/gone.wav"));
}

#[test]
fn one_file_chooser_opens_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Arc::new(Desktop::default());
    *desktop.waiting.lock().unwrap() = Some(Vec::new());
    let core = core(dir.path());
    core.use_sound_files(desktop.clone());
    press(&core, "own-ring", "choose");
    press(&core, "own-mention", "choose");
    let mut open = desktop.waiting.lock().unwrap().take().unwrap();
    assert_eq!(open.len(), 1);

    open.pop().unwrap()(Err(SoundFileError::NoChooser));
    let hint = row(&core, "own-ring").unwrap().hint;
    assert_eq!(hint, Some(SoundFileError::NoChooser.to_string()));
    *desktop.next.lock().unwrap() = Some("/a.ogg".into());
    press(&core, "own-mention", "choose");
    assert_eq!(
        shown(&core, "own-mention"),
        "Plays the first 3 seconds of a.ogg."
    );
}

#[test]
fn a_long_name_is_shortened_in_the_middle() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Arc::new(Desktop::default());
    let core = core(dir.path());
    core.use_sound_files(desktop.clone());
    let name = "a_ringtone_from_my_old_phone_(final_version)_été.ogg";
    *desktop.next.lock().unwrap() = Some(Path::new("/music").join(name));
    press(&core, "own-ring", "choose");
    assert_eq!(
        shown(&core, "own-ring"),
        "Plays the first 3 seconds of a_ringtone_from_my_old_p…ion)_été.ogg."
    );
}

#[test]
fn play_plays_the_rows_own_sound() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    let heard = Arc::new(Heard::default());
    core.attach_events(heard.clone());
    core.use_sound_files(Arc::new(Desktop::default()));
    press(&core, "own-ring", "play");
    press(&core, "own-mention", "play");
    assert_eq!(*heard.0.lock().unwrap(), [SoundId::Ring, SoundId::Mention]);
}

/// A desktop whose Do Not Disturb is always on.
struct Busy;

impl photon_platform::do_not_disturb::DoNotDisturb for Busy {
    fn unless_on(&self, _act: Box<dyn FnOnce() + Send>) {}
}

#[test]
fn play_is_heard_while_the_desktop_is_on_do_not_disturb() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    let heard = Arc::new(Heard::default());
    core.attach_events(heard.clone());
    core.use_sound_files(Arc::new(Desktop::default()));
    core.use_do_not_disturb(Arc::new(Busy));
    press(&core, "own-ring", "play");
    assert_eq!(*heard.0.lock().unwrap(), [SoundId::Ring]);
}
