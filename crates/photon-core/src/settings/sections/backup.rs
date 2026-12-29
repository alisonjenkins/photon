//! The settings file page: the settings saved to a file, and taken from one.
//!
//! What travels is [`transfer`](crate::settings::transfer)'s. Saving the file and asking for
//! one are the platform's, behind [`SettingsFiles`]; without one there is no page.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_text::tr;

use crate::settings::SettingsService;

/// The page's place in the list: after Search.
pub const PAGE: PageInfo = PageInfo {
    id: "backup",
    title: "Settings file",
    group: PageGroup::Computer,
    order: 75,
};

/// The row that saves the settings.
pub const SAVE: &str = "save";
/// Its button.
pub const SAVE_ACTION: &str = "save";
/// The row that takes settings from a file.
pub const LOAD: &str = "load";
/// Its button.
pub const CHOOSE: &str = "choose";

/// What the saved file is called, if no file has that name yet.
pub const FILE_NAME: &str = "photon-settings.json";

/// Why a settings file could not be saved or read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SettingsFileError {
    /// The desktop could not ask for a file.
    #[error("The file chooser did not open.")]
    NoChooser,
    /// The chosen file is gone, too big or may not be read.
    #[error("The file could not be read. Nothing was changed.")]
    Unreadable,
    /// There is no folder to save in, or it can't be written.
    #[error("The file could not be saved to Downloads.")]
    NotSaved,
}

/// Told where the file went.
pub type OnSaved = Box<dyn FnOnce(Result<PathBuf, SettingsFileError>) + Send>;
/// Told what is in the file the user chose; `None` when they closed the chooser.
pub type OnRead = Box<dyn FnOnce(Result<Option<Vec<u8>>, SettingsFileError>) + Send>;

/// Saves and reads settings files. Both return at once and answer from any thread.
pub trait SettingsFiles: Send + Sync {
    /// Save `bytes` to Downloads as `name`, or a name like it when that is taken.
    fn save(&self, name: &'static str, bytes: Vec<u8>, saved: OnSaved);
    /// Ask the user for a file and read it, up to
    /// [`MAX_BYTES`](crate::settings::transfer::MAX_BYTES).
    fn choose(&self, read: OnRead);
}

#[derive(Default)]
struct State {
    files: Option<Arc<dyn SettingsFiles>>,
    /// A file is being saved, or the chooser is open.
    busy: bool,
    /// What the last press came to, and the row it is shown on.
    outcome: Option<(&'static str, String)>,
}

/// What the page asks and shows.
#[derive(Default)]
pub struct BackupPage(Mutex<State>);

impl std::fmt::Debug for BackupPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupPage").finish_non_exhaustive()
    }
}

impl BackupPage {
    /// Save and ask through `files` from now on, and show the page in `settings`.
    pub(crate) fn use_files(&self, files: Arc<dyn SettingsFiles>, settings: &SettingsService) {
        self.state().files = Some(files);
        self.show(settings);
    }

    /// Apply `edit` to `row`.
    pub(crate) fn edit(
        self: &Arc<Self>,
        row: &str,
        edit: &Edit,
        settings: &Arc<SettingsService>,
    ) -> Result<(), SettingsEditError> {
        let mut state = self.state();
        let files = state
            .files
            .clone()
            .ok_or_else(|| SettingsEditError::UnknownPage {
                page: PAGE.id.to_owned(),
            })?;
        let saves = match (row, edit) {
            (SAVE, Edit::Action(SAVE_ACTION)) => true,
            (LOAD, Edit::Action(CHOOSE)) => false,
            _ => {
                return Err(SettingsEditError::UnknownRow {
                    page: PAGE.id.to_owned(),
                    row: row.to_owned(),
                });
            }
        };
        if std::mem::replace(&mut state.busy, true) {
            tracing::debug!("a settings file is already being saved or chosen");
            return Ok(());
        }
        drop(state);
        if saves {
            self.save(files.as_ref(), settings);
        } else {
            self.choose(files.as_ref(), settings);
        }
        Ok(())
    }

    fn save(self: &Arc<Self>, files: &dyn SettingsFiles, settings: &Arc<SettingsService>) {
        let bytes = match settings.gather() {
            Ok(bytes) => bytes,
            Err(error) => return self.end(settings, SAVE, Some(error.to_string())),
        };
        let page = Arc::clone(self);
        let settings = Arc::clone(settings);
        let saved = move |saved: Result<PathBuf, SettingsFileError>| {
            let outcome = match saved {
                Ok(path) => {
                    tracing::info!("settings saved to a file");
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    tr!("Saved {name} to Downloads.", name = name)
                }
                Err(error) => error.to_string(),
            };
            page.end(&settings, SAVE, Some(outcome));
        };
        files.save(FILE_NAME, bytes, Box::new(saved));
    }

    fn choose(self: &Arc<Self>, files: &dyn SettingsFiles, settings: &Arc<SettingsService>) {
        let page = Arc::clone(self);
        let settings = Arc::clone(settings);
        files.choose(Box::new(move |read| {
            let outcome = match read {
                Ok(Some(bytes)) => Some(settings.keep_for_next_start(&bytes).map_or_else(
                    |error| error.to_string(),
                    |()| "Quit Photon and start it again to use these settings.".to_owned(),
                )),
                Ok(None) => None,
                Err(error) => Some(error.to_string()),
            };
            page.end(&settings, LOAD, outcome);
        }));
    }

    /// The press on `row` came to `outcome`, or to nothing: what was shown before stays then.
    fn end(&self, settings: &SettingsService, row: &'static str, outcome: Option<String>) {
        let mut state = self.state();
        state.busy = false;
        if let Some(outcome) = outcome {
            state.outcome = Some((row, outcome));
        }
        drop(state);
        self.show(settings);
    }

    fn show(&self, settings: &SettingsService) {
        let state = self.state();
        let hint = |row: &str, usual: &str| match &state.outcome {
            Some((at, outcome)) if *at == row => outcome.clone(),
            _ => usual.to_owned(),
        };
        let rows = vec![
            Row::note(SAVE, "Save your settings to a file")
                .hint(hint(
                    SAVE,
                    "To use them on another computer. Your account, keys, devices, camera \
                     effects and own sounds are not in it.",
                ))
                .action(SAVE_ACTION, "Save"),
            Row::note(LOAD, "Use settings from a file")
                .hint(hint(
                    LOAD,
                    "They take the place of the ones here the next time Photon starts.",
                ))
                .action(CHOOSE, "Choose a file"),
        ];
        drop(state);
        settings.show(Page { info: PAGE, rows });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
