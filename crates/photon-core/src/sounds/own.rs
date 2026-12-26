//! The user's own sounds: a file in place of the mention sound or the ringtone, and files to
//! play into calls from the soundboard.
//!
//! The core keeps which files were chosen and shows them on the sounds page. Asking for a file
//! and reading it is the platform's, behind [`SoundFiles`]; a GUI without one shows no rows.
//! The built-in sound plays until a file has been read, and when one can't be. The soundboard
//! shows a file once it has been read.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_api::settings::{Edit, Row, SettingsEditError};
use photon_api::sounds::{BoardSound, OwnSlot, SoundId};
use photon_platform::sound::SoundClip;
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::calls::CallShared;
use crate::settings::sections::sounds::PAGE;
use crate::settings::{Setting, SettingsService};
use crate::sounds::board::OwnSound;

const CHOOSE: &str = "choose";
const BUILT_IN: &str = "built-in";
const PLAY: &str = "play";
const REMOVE: &str = "remove";

/// How much of a file plays as `sound`. An incoming call rings again after as long as this, and
/// stops between rings; the soundboard has more time.
#[must_use]
pub const fn longest(sound: SoundId) -> Duration {
    match sound {
        SoundId::Board(_) => Duration::from_secs(10),
        _ => Duration::from_secs(3),
    }
}

/// Why a file can't be used as a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SoundFileError {
    /// The file is gone or may not be read.
    #[error("The file could not be read. The sound was not changed.")]
    Unreadable,
    /// It is no sound, or of a kind Photon does not know.
    #[error("Photon can play WAV, OGG Vorbis, MP3 and FLAC files. The sound was not changed.")]
    NotASound,
    /// The desktop could not ask for a file.
    #[error("The file chooser did not open.")]
    NoChooser,
}

/// Told which file the user chose; `None` when they closed the chooser.
pub type OnChosen = Box<dyn FnOnce(Result<Option<PathBuf>, SoundFileError>) + Send>;
/// Told what of the file plays, or why it can't. A sound for the soundboard comes at the rate a
/// call sends, [`STAGE_RATE`](photon_platform::voice::STAGE_RATE).
pub type OnLoaded = Box<dyn FnOnce(Result<SoundClip, SoundFileError>) + Send>;

/// Asks for sound files and plays them. Both return at once and answer from any thread.
pub trait SoundFiles: Send + Sync {
    /// Ask the user for a sound file.
    fn choose(&self, chosen: OnChosen);
    /// Play the start of `file`, up to [`longest`], as `sound` from now on. What played before
    /// stays when it can't be read.
    fn load(&self, sound: SoundId, file: PathBuf, loaded: OnLoaded);
    /// Play the built-in `sound` again.
    fn use_built_in(&self, sound: SoundId);
}

/// The files chosen, by the sound they stand in for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnSoundFiles {
    mention: Option<PathBuf>,
    ring: Option<PathBuf>,
    board: [Option<PathBuf>; 4],
}

impl Setting for OwnSoundFiles {
    const KEY: &'static str = "own-sounds";
}

/// A sound that a file can stand in for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Mention,
    Ring,
    Board(OwnSlot),
}

impl Slot {
    const ALL: [Self; 6] = [
        Self::Ring,
        Self::Mention,
        Self::Board(OwnSlot::First),
        Self::Board(OwnSlot::Second),
        Self::Board(OwnSlot::Third),
        Self::Board(OwnSlot::Fourth),
    ];

    fn of(row: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.row() == row)
    }

    const fn row(self) -> &'static str {
        match self {
            Self::Mention => "own-mention",
            Self::Ring => "own-ring",
            Self::Board(OwnSlot::First) => "own-board-1",
            Self::Board(OwnSlot::Second) => "own-board-2",
            Self::Board(OwnSlot::Third) => "own-board-3",
            Self::Board(OwnSlot::Fourth) => "own-board-4",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Mention => "Mention sound",
            Self::Ring => "Ringtone",
            Self::Board(OwnSlot::First) => "Soundboard: your sound 1",
            Self::Board(OwnSlot::Second) => "Soundboard: your sound 2",
            Self::Board(OwnSlot::Third) => "Soundboard: your sound 3",
            Self::Board(OwnSlot::Fourth) => "Soundboard: your sound 4",
        }
    }

    const fn sound(self) -> SoundId {
        match self {
            Self::Mention => SoundId::Mention,
            Self::Ring => SoundId::Ring,
            Self::Board(slot) => SoundId::Board(BoardSound::Own(slot)),
        }
    }

    const fn file(self, files: &OwnSoundFiles) -> Option<&PathBuf> {
        match self {
            Self::Mention => files.mention.as_ref(),
            Self::Ring => files.ring.as_ref(),
            Self::Board(slot) => of_slot(slot, &files.board),
        }
    }

    const fn file_mut(self, files: &mut OwnSoundFiles) -> &mut Option<PathBuf> {
        match self {
            Self::Mention => &mut files.mention,
            Self::Ring => &mut files.ring,
            Self::Board(slot) => {
                let [first, second, third, fourth] = &mut files.board;
                match slot {
                    OwnSlot::First => first,
                    OwnSlot::Second => second,
                    OwnSlot::Third => third,
                    OwnSlot::Fourth => fourth,
                }
            }
        }
    }

    /// What the row says with `file` chosen, or with none.
    fn hint(self, file: Option<&PathBuf>) -> String {
        match (file, self) {
            (Some(file), _) => tr!(
                "Plays the first {seconds} seconds of {name}.",
                seconds = longest(self.sound()).as_secs(),
                name = name_of(file)
            ),
            (None, Self::Board(_)) => {
                "Choose a file to play into calls. It joins the others on the soundboard.".to_owned()
            }
            (None, _) => "The built-in sound. A file of yours can play instead.".to_owned(),
        }
    }
}

const fn of_slot(slot: OwnSlot, files: &[Option<PathBuf>; 4]) -> Option<&PathBuf> {
    let [first, second, third, fourth] = files;
    match slot {
        OwnSlot::First => first.as_ref(),
        OwnSlot::Second => second.as_ref(),
        OwnSlot::Third => third.as_ref(),
        OwnSlot::Fourth => fourth.as_ref(),
    }
}

struct State {
    settings: Arc<SettingsService>,
    files: Option<Arc<dyn SoundFiles>>,
    /// The file chooser is open.
    choosing: bool,
    /// What went wrong last, for the row it is shown on.
    problem: Option<(Slot, String)>,
}

/// The user's own sounds, and their rows on the sounds page.
pub struct OwnSounds {
    state: Mutex<State>,
    /// Plays those for the soundboard.
    calls: Arc<CallShared>,
}

impl std::fmt::Debug for OwnSounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnSounds").finish_non_exhaustive()
    }
}

impl OwnSounds {
    pub(crate) fn new(settings: Arc<SettingsService>, calls: Arc<CallShared>) -> Self {
        settings.keep::<OwnSoundFiles>();
        Self {
            state: Mutex::new(State {
                settings,
                files: None,
                choosing: false,
                problem: None,
            }),
            calls,
        }
    }

    /// Keep the choices in `settings` from now on.
    pub(crate) fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<OwnSoundFiles>();
        self.state().settings = settings;
    }

    /// Ask for and play files through `files`, starting with those chosen before.
    pub(crate) fn use_files(self: &Arc<Self>, files: Arc<dyn SoundFiles>) {
        let kept = self.kept();
        for slot in Slot::ALL {
            if let Some(file) = slot.file(&kept) {
                let own = Arc::clone(self);
                let name = name_of(file);
                let chosen = file.clone();
                let loaded = move |loaded: Result<SoundClip, SoundFileError>| match loaded {
                    Ok(clip) => own.put_on_board(slot, &chosen, clip),
                    Err(error) => {
                        tracing::warn!(sound = ?slot, %error, "own sound not loaded");
                        let why = match slot {
                            Slot::Board(_) => tr!(
                                "{name} could not be read, so it is not on the soundboard.",
                                name = name
                            ),
                            Slot::Mention | Slot::Ring => tr!(
                                "{name} could not be read, so the built-in sound plays.",
                                name = name
                            ),
                        };
                        own.fail(slot, why);
                    }
                };
                files.load(slot.sound(), file.clone(), Box::new(loaded));
            }
        }
        self.state().files = Some(files);
        self.show();
    }

    /// Whether `row` of the sounds page is one of these.
    pub(crate) fn has(row: &str) -> bool {
        Slot::of(row).is_some()
    }

    /// Apply `edit` to `row`. Returns the sound to play when the user asked to hear it.
    pub(crate) fn edit(
        self: &Arc<Self>,
        row: &str,
        edit: &Edit,
    ) -> Result<Option<SoundId>, SettingsEditError> {
        let unknown = || SettingsEditError::UnknownRow {
            page: PAGE.id.to_owned(),
            row: row.to_owned(),
        };
        let slot = Slot::of(row).ok_or_else(unknown)?;
        let files = self.state().files.clone().ok_or_else(unknown)?;
        match edit {
            Edit::Action(PLAY) => return Ok(Some(slot.sound())),
            Edit::Action(CHOOSE) => self.choose(slot, &files),
            Edit::Action(BUILT_IN | REMOVE) => {
                files.use_built_in(slot.sound());
                if let Slot::Board(slot) = slot {
                    self.calls.show_own_sound(slot, None);
                }
                self.keep(slot, None);
            }
            _ => return Err(unknown()),
        }
        Ok(None)
    }

    fn choose(self: &Arc<Self>, slot: Slot, files: &Arc<dyn SoundFiles>) {
        if std::mem::replace(&mut self.state().choosing, true) {
            tracing::debug!("the file chooser is already open");
            return;
        }
        let own = Arc::clone(self);
        let player = Arc::clone(files);
        files.choose(Box::new(move |chosen| {
            own.state().choosing = false;
            match chosen {
                Ok(Some(file)) => own.try_out(slot, &player, file),
                Ok(None) => own.settle(),
                Err(error) => own.fail(slot, error.to_string()),
            }
        }));
    }

    /// Use `file` if it plays.
    fn try_out(self: &Arc<Self>, slot: Slot, files: &Arc<dyn SoundFiles>, file: PathBuf) {
        let own = Arc::clone(self);
        let chosen = file.clone();
        let loaded = move |loaded: Result<SoundClip, SoundFileError>| match loaded {
            Ok(clip) => {
                own.put_on_board(slot, &chosen, clip);
                own.keep(slot, Some(chosen));
            }
            Err(error) => {
                tracing::info!(sound = ?slot, ?error, "chosen file can't be a sound");
                own.fail(slot, error.to_string());
            }
        };
        files.load(slot.sound(), file, Box::new(loaded));
    }

    /// Offer `clip`, read from `file`, on the soundboard when `slot` is a place on it.
    fn put_on_board(&self, slot: Slot, file: &Path, clip: SoundClip) {
        if let Slot::Board(slot) = slot {
            let own = OwnSound::new(file, clip);
            self.calls.show_own_sound(slot, Some(own));
        }
    }

    fn keep(&self, slot: Slot, file: Option<PathBuf>) {
        let mut state = self.state();
        let mut files: OwnSoundFiles = state.settings.value().unwrap_or_default();
        *slot.file_mut(&mut files) = file;
        // It plays either way; only the next start would forget it.
        state.problem = state
            .settings
            .set(&files)
            .err()
            .map(|_| (slot, "The choice could not be saved.".to_owned()));
        drop(state);
        self.show();
    }

    fn fail(&self, slot: Slot, why: String) {
        self.state().problem = Some((slot, why));
        self.show();
    }

    /// Nothing changed; an earlier reason has been read.
    fn settle(&self) {
        self.state().problem = None;
        self.show();
    }

    fn show(&self) {
        let state = self.state();
        let files: OwnSoundFiles = state.settings.value().unwrap_or_default();
        // One empty place on the soundboard is offered at a time.
        let next = Slot::ALL
            .into_iter()
            .find(|slot| matches!(slot, Slot::Board(_)) && slot.file(&files).is_none());
        let rows = Slot::ALL
            .into_iter()
            .filter(|slot| {
                !matches!(slot, Slot::Board(_)) || slot.file(&files).is_some() || next == Some(*slot)
            })
            .map(|slot| {
                let file = slot.file(&files);
                let hint = match &state.problem {
                    Some((with, why)) if *with == slot => why.clone(),
                    _ => slot.hint(file),
                };
                let row = Row::note(slot.row(), slot.label())
                    .hint(hint)
                    .action(CHOOSE, "Choose file");
                match (slot, file) {
                    (Slot::Board(_), None) => row,
                    (Slot::Board(_), Some(_)) => row.action(REMOVE, "Remove").action(PLAY, "Play"),
                    (_, None) => row.action(PLAY, "Play"),
                    (_, Some(_)) => row.action(BUILT_IN, "Use built in").action(PLAY, "Play"),
                }
            })
            .collect();
        state.settings.show_more(PAGE.id, "own-sounds", rows);
        drop(state);
    }

    fn kept(&self) -> OwnSoundFiles {
        self.state().settings.value().unwrap_or_default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The name of `file`, short enough for its row.
pub(crate) fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    shortened(&name.to_string_lossy(), 24, 12)
}

/// `name`, or its first `start` and last `end` characters when it is longer than both.
pub(super) fn shortened(name: &str, start: usize, end: usize) -> String {
    let length = name.chars().count();
    if length <= start.saturating_add(end) {
        return name.to_owned();
    }
    let first: String = name.chars().take(start).collect();
    let last: String = name.chars().skip(length.saturating_sub(end)).collect();
    format!("{first}…{last}")
}
