//! The user's own notification sounds, through the settings page (spec 021, B102).
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::settings::{Edit, Row, SettingsApi};
use photon_api::sounds::{BoardSound, OwnSlot, SoundId};
use photon_core::Core;
use photon_core::settings::{FsStorage, SettingsService};
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;
use photon_core::sounds::own::{OnChosen, OnLoaded, SoundFileError, SoundFiles};
use photon_platform::sound::SoundClip;
use photon_platform::voice::STAGE_RATE;

/// A second of sound, as a call sends it.
fn clip() -> SoundClip {
    SoundClip {
        sample_rate: STAGE_RATE,
        samples: vec![0.5; 48_000].into(),
    }
}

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
            loaded(Ok(clip()));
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

const FIRST: BoardSound = BoardSound::Own(OwnSlot::First);

/// The user's sounds on the soundboard, by name.
fn on_board(core: &Core<()>) -> Vec<(BoardSound, String)> {
    let call = core.calls().vm().snapshot();
    call.own_sounds
        .iter()
        .map(|own| (own.sound, own.name.to_string()))
        .collect()
}

/// In a call with the microphone on.
fn join(core: &Core<()>) {
    let mut detail = CallDetail::default();
    detail.call.state = CallState::Connected;
    detail.controls.microphone_live = true;
    core.calls().publish_detail(detail);
}

fn choose(core: &Core<()>, desktop: &Desktop, row: &str, file: &str) {
    *desktop.next.lock().unwrap() = Some(file.into());
    press(core, row, "choose");
}

#[test]
fn a_file_for_the_soundboard_plays_into_calls_and_holds_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Arc::new(Desktop::default());
    let first = core(dir.path());
    first.use_sound_files(desktop.clone());
    join(&first);
    first.calls().play_to_call(FIRST);
    assert!(!first.calls().voice().sounds().is_playing(), "nothing chosen");

    choose(&first, &desktop, "own-board-1", "/music/our_long_victory_song.ogg");
    let shown_as = vec![(FIRST, "our_long_vic…song".to_owned())];
    assert_eq!(on_board(&first), shown_as);
    first.calls().play_to_call(FIRST);
    assert!(first.calls().voice().sounds().is_playing());

    let second = core(dir.path());
    second.use_sound_files(Arc::new(Desktop::default()));
    assert_eq!(on_board(&second), shown_as);
    // A change in the call leaves them.
    join(&second);
    assert_eq!(on_board(&second), shown_as);
    press(&second, "own-board-1", "remove");
    assert_eq!(on_board(&second), []);
    second.calls().play_to_call(FIRST);
    assert!(!second.calls().voice().sounds().is_playing());
}

#[test]
fn one_empty_place_on_the_soundboard_is_offered_and_a_bad_file_takes_none() {
    let dir = tempfile::tempdir().unwrap();
    let desktop = Arc::new(Desktop::default());
    let core = core(dir.path());
    core.use_sound_files(desktop.clone());
    let actions = |id: &str| {
        row(&core, id).map(|row| row.actions.iter().map(|action| action.id).collect::<Vec<_>>())
    };
    assert_eq!(actions("own-board-1"), Some(vec!["choose"]));
    assert_eq!(actions("own-board-2"), None);
    choose(&core, &desktop, "own-board-1", "/notes.txt");
    assert_eq!(on_board(&core), []);
    assert_eq!(
        shown(&core, "own-board-1"),
        SoundFileError::NotASound.to_string()
    );

    choose(&core, &desktop, "own-board-1", "/one.ogg");
    assert_eq!(actions("own-board-1"), Some(vec!["choose", "remove", "play"]));
    assert_eq!(
        shown(&core, "own-board-1"),
        "Plays the first 10 seconds of one.ogg."
    );
    choose(&core, &desktop, "own-board-2", "/two.ogg");
    press(&core, "own-board-1", "remove");
    assert_eq!(on_board(&core).len(), 1);
    assert_eq!(actions("own-board-3"), None, "the first place is free again");
    choose(&core, &desktop, "own-board-1", "/three.ogg");
    let names: Vec<_> = on_board(&core).into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["three", "two"]);
    assert!(actions("own-board-3").is_some());
}

#[test]
fn a_soundboard_file_gone_since_the_last_start_is_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings-own-sounds.json"),
        br#"{"board":["/gone.wav",null,null,null]}"#,
    )
    .unwrap();
    let core = core(dir.path());
    core.use_sound_files(Arc::new(Desktop::default()));
    assert_eq!(
        shown(&core, "own-board-1"),
        "gone.wav could not be read, so it is not on the soundboard."
    );
    assert_eq!(on_board(&core), []);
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
