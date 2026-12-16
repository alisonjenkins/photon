//! The settings the core serves: pages of rows over settings kept in a [`SettingsStorage`].

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::settings::{Edit, Page, PageInfo, Row, SettingsEditError, SettingsVm};

use super::store::{MemoryStorage, Setting, SettingsError, SettingsStorage, read, write};

/// What a page did with an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    /// The value changed.
    Changed,
    /// The edit was for this page but left the value as it was.
    Unchanged,
    /// No row of this page takes this edit.
    NotMine,
}

impl Applied {
    /// Sets `slot` to `value`, and says whether that changed it.
    pub fn of<T: PartialEq>(slot: &mut T, value: T) -> Self {
        if *slot == value {
            Self::Unchanged
        } else {
            *slot = value;
            Self::Changed
        }
    }
}

/// A setting with a page on the settings screen.
pub trait SettingsPage: Setting {
    /// The page's place in the list.
    const PAGE: PageInfo;

    /// The rows the page shows for this value.
    fn rows(&self) -> Vec<Row>;

    /// Applies an edit to row `row`.
    fn apply(&mut self, row: &str, edit: &Edit) -> Applied;
}

trait Entry: Send {
    fn info(&self) -> PageInfo;
    fn rows(&self) -> Vec<Row>;
    fn apply(&mut self, row: &str, edit: &Edit) -> Applied;
    fn save(&self, storage: &dyn SettingsStorage, dir: &Path) -> Result<(), SettingsError>;
    fn value(&self) -> &dyn Any;
}

struct Slot<S>(S);

impl<S: SettingsPage> Entry for Slot<S> {
    fn info(&self) -> PageInfo {
        S::PAGE
    }

    fn rows(&self) -> Vec<Row> {
        self.0.rows()
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        self.0.apply(row, edit)
    }

    fn save(&self, storage: &dyn SettingsStorage, dir: &Path) -> Result<(), SettingsError> {
        write(storage, dir, &self.0)
    }

    fn value(&self) -> &dyn Any {
        &self.0
    }
}

/// The pages, the values behind them and where they are kept.
pub struct SettingsService {
    storage: Arc<dyn SettingsStorage>,
    dir: Option<PathBuf>,
    entries: Mutex<Vec<Box<dyn Entry>>>,
    vm: Observable<SettingsVm>,
}

impl std::fmt::Debug for SettingsService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsService")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl SettingsService {
    /// A service keeping its files in `dir` of `storage`. With no `dir` nothing is kept.
    /// `wake` asks the UI for a frame after every publish.
    #[must_use]
    pub fn new(storage: Arc<dyn SettingsStorage>, dir: Option<PathBuf>, wake: fn()) -> Self {
        Self {
            storage,
            dir,
            entries: Mutex::new(Vec::new()),
            vm: Observable::new(SettingsVm::default(), wake),
        }
    }

    /// A service that keeps nothing: every start is at the defaults.
    #[must_use]
    pub fn in_memory(wake: fn()) -> Self {
        Self::new(Arc::new(MemoryStorage::default()), None, wake)
    }

    /// Adds `S`'s page, with its value read from storage. A file that cannot be read leaves
    /// the defaults, and says so. A page whose id is taken is not added.
    pub fn register<S: SettingsPage>(&self) {
        let mut value = S::default();
        if let Some(dir) = &self.dir {
            match read::<S>(self.storage.as_ref(), dir) {
                Ok(Some(read)) => {
                    tracing::debug!(key = S::KEY, "settings.load");
                    value = read;
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(key = S::KEY, %error, "settings.load failed; using the defaults");
                }
            }
        }
        let mut entries = self.lock();
        if entries.iter().any(|entry| entry.info().id == S::PAGE.id) {
            tracing::warn!(
                page = S::PAGE.id,
                "settings page added twice; keeping the first"
            );
            return;
        }
        let at = entries.partition_point(|entry| {
            let info = entry.info();
            (info.order, info.id) < (S::PAGE.order, S::PAGE.id)
        });
        entries.insert(at, Box::new(Slot(value)));
        self.publish(&entries);
        drop(entries);
    }

    /// The pages as last published.
    #[must_use]
    pub const fn vm(&self) -> &Observable<SettingsVm> {
        &self.vm
    }

    /// `S`'s current value, for the core's own use of it; `None` when `S` was not registered.
    /// A GUI reads the pages instead, through [`Self::vm`].
    pub(crate) fn value<S: SettingsPage>(&self) -> Option<S> {
        self.lock()
            .iter()
            .find_map(|entry| entry.value().downcast_ref::<S>().cloned())
    }

    /// See [`photon_api::settings::SettingsApi::edit_setting`].
    ///
    /// # Errors
    /// [`SettingsEditError`].
    pub fn edit(&self, page: &str, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let mut entries = self.lock();
        let entry = entries
            .iter_mut()
            .find(|entry| entry.info().id == page)
            .ok_or_else(|| SettingsEditError::UnknownPage {
                page: page.to_owned(),
            })?;
        match entry.apply(row, edit) {
            Applied::NotMine => {
                return Err(SettingsEditError::UnknownRow {
                    page: page.to_owned(),
                    row: row.to_owned(),
                });
            }
            Applied::Unchanged => return Ok(()),
            Applied::Changed => {}
        }
        let saved = self
            .dir
            .as_deref()
            .map_or(Ok(()), |dir| entry.save(self.storage.as_ref(), dir));
        self.publish(&entries);
        drop(entries);
        match saved {
            Ok(()) => {
                tracing::info!(page, "settings.saved");
                Ok(())
            }
            Err(error) => {
                tracing::warn!(page, %error, "settings.save failed");
                Err(SettingsEditError::Save {
                    page: page.to_owned(),
                    reason: error.to_string(),
                })
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Box<dyn Entry>>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, entries: &[Box<dyn Entry>]) {
        let pages: Arc<[Page]> = entries
            .iter()
            .map(|entry| Page {
                info: entry.info(),
                rows: entry.rows(),
            })
            .collect();
        self.vm.publish(SettingsVm { pages });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::sections::notifications::NotificationPrefs;
    use crate::settings::sections::sounds::SoundPrefs;

    fn wake() {}

    #[test]
    fn a_registered_value_reads_back_as_edited_and_an_unregistered_one_is_none() {
        let service = SettingsService::in_memory(wake);
        service.register::<NotificationPrefs>();
        assert_eq!(
            service.value::<NotificationPrefs>(),
            Some(NotificationPrefs::default())
        );
        let edited = service.edit(NotificationPrefs::PAGE.id, "desktop", &Edit::Toggle(false));
        assert_eq!(edited, Ok(()));
        assert_eq!(
            service.value::<NotificationPrefs>(),
            Some(NotificationPrefs { desktop: false })
        );
        assert_eq!(service.value::<SoundPrefs>(), None);
    }
}
