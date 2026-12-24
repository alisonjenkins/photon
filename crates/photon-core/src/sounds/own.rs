//! The user's own notification sounds: a file in place of the mention sound or the ringtone.
//!
//! The core keeps which files were chosen and shows them on the sounds page. Asking for a file
//! and reading it is the platform's, behind [`SoundFiles`]; a GUI without one shows no rows.
//! The built-in sound plays until a file has been read, and when one can't be.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::settings::{Edit, Row, SettingsEditError};
use photon_api::sounds::SoundId;
use serde::{Deserialize, Serialize};

use crate::settings::sections::sounds::PAGE;
use crate::settings::{Setting, SettingsService};

const CHOOSE: &str = "choose";
const BUILT_IN: &str = "built-in";
const PLAY: &str = "play";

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
/// Told whether the file can be played.
pub type OnLoaded = Box<dyn FnOnce(Result<(), SoundFileError>) + Send>;

/// Asks for sound files and plays them. Both return at once and answer from any thread.
pub trait SoundFiles: Send + Sync {
    /// Ask the user for a sound file.
    fn choose(&self, chosen: OnChosen);
    /// Play the start of `file` as `sound` from now on. What played before stays when it can't be read.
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
}

impl Setting for OwnSoundFiles {
    const KEY: &'static str = "own-sounds";
}

/// A sound that a file can stand in for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Mention,
    Ring,
}

impl Slot {
    const ALL: [Self; 2] = [Self::Ring, Self::Mention];

    fn of(row: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.row() == row)
    }

    const fn row(self) -> &'static str {
        match self {
            Self::Mention => "own-mention",
            Self::Ring => "own-ring",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Mention => "Mention sound",
            Self::Ring => "Ringtone",
        }
    }

    const fn sound(self) -> SoundId {
        match self {
            Self::Mention => SoundId::Mention,
            Self::Ring => SoundId::Ring,
        }
    }

    const fn file(self, files: &OwnSoundFiles) -> Option<&PathBuf> {
        match self {
            Self::Mention => files.mention.as_ref(),
            Self::Ring => files.ring.as_ref(),
        }
    }

    const fn file_mut(self, files: &mut OwnSoundFiles) -> &mut Option<PathBuf> {
        match self {
            Self::Mention => &mut files.mention,
            Self::Ring => &mut files.ring,
        }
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
pub struct OwnSounds(Mutex<State>);

impl std::fmt::Debug for OwnSounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OwnSounds").finish_non_exhaustive()
    }
}

impl OwnSounds {
    pub(crate) fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<OwnSoundFiles>();
        Self(Mutex::new(State {
            settings,
            files: None,
            choosing: false,
            problem: None,
        }))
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
                let loaded = move |loaded: Result<(), SoundFileError>| {
                    if let Err(error) = loaded {
                        tracing::warn!(sound = ?slot, %error, "own sound not loaded");
                        let why = format!("{name} could not be read, so the built-in sound plays.");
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
            Edit::Action(BUILT_IN) => {
                files.use_built_in(slot.sound());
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
        let loaded = move |loaded: Result<(), SoundFileError>| match loaded {
            Ok(()) => own.keep(slot, Some(chosen)),
            Err(error) => {
                tracing::info!(sound = ?slot, ?error, "chosen file can't be a sound");
                own.fail(slot, error.to_string());
            }
        };
        files.load(slot.sound(), file, Box::new(loaded));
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
        let rows = Slot::ALL
            .into_iter()
            .map(|slot| {
                let file = slot.file(&files);
                let hint = match (&state.problem, file) {
                    (Some((with, why)), _) if *with == slot => why.clone(),
                    (_, Some(file)) => {
                        format!("Plays the first 3 seconds of {}.", name_of(file))
                    }
                    (_, None) => "The built-in sound. A file of yours can play instead.".to_owned(),
                };
                let row = Row::note(slot.row(), slot.label())
                    .hint(hint)
                    .action(CHOOSE, "Choose file");
                let row = if file.is_some() {
                    row.action(BUILT_IN, "Use built in")
                } else {
                    row
                };
                row.action(PLAY, "Play")
            })
            .collect();
        state.settings.show_more(PAGE.id, rows);
        drop(state);
    }

    fn kept(&self) -> OwnSoundFiles {
        self.state().settings.value().unwrap_or_default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The name of `file`, short enough for its row.
pub(crate) fn name_of(file: &Path) -> String {
    const START: usize = 24;
    const END: usize = 12;
    let name = file
        .file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy();
    let length = name.chars().count();
    if length <= START.saturating_add(END) {
        return name.into_owned();
    }
    let start: String = name.chars().take(START).collect();
    let end: String = name.chars().skip(length.saturating_sub(END)).collect();
    format!("{start}…{end}")
}
