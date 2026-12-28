//! The settings the core serves: pages of rows over settings kept in a [`SettingsStorage`].

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::settings::{Edit, Page, PageInfo, Row, SettingsEditError, SettingsVm};

use super::in_language::in_language;
use super::left_out::LeftOut;
use super::left_out::without;
use super::store::{MemoryStorage, Setting, SettingsError, SettingsStorage, read, write};
use super::transfer::{self, TransferError};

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

/// A page the core builds from its other state: nothing of it is kept, and no edit changes
/// it. Its action buttons are handled before the service sees them.
struct Shown(Page);

impl Entry for Shown {
    fn info(&self) -> PageInfo {
        self.0.info
    }

    fn rows(&self) -> Vec<Row> {
        self.0.rows.clone()
    }

    fn apply(&mut self, _row: &str, _edit: &Edit) -> Applied {
        Applied::NotMine
    }

    fn save(&self, _storage: &dyn SettingsStorage, _dir: &Path) -> Result<(), SettingsError> {
        Ok(())
    }

    fn value(&self) -> &dyn Any {
        &()
    }
}

/// Rows shown beside a page's own.
type Beside = Mutex<Vec<RowsFrom>>;

/// The rows one feature shows beside a page's own. A page may have them from several.
struct RowsFrom {
    page: &'static str,
    /// The feature they are from, which gives them their place among the others.
    from: &'static str,
    rows: Vec<Row>,
}

/// The pages, the values behind them and where they are kept.
pub struct SettingsService {
    storage: Arc<dyn SettingsStorage>,
    dir: Option<PathBuf>,
    entries: Mutex<Vec<Box<dyn Entry>>>,
    /// Values kept with no page of their own; a page the core builds shows them.
    kept: Mutex<Vec<Box<dyn Any + Send>>>,
    /// Rows the core shows below a page's own, by the page's id. Locked after `entries`.
    more: Beside,
    /// Rows the core shows above a page's own, as `more` has those below.
    above: Beside,
    /// What this build has no use for.
    left_out: &'static [LeftOut],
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
    /// `wake` asks the UI for a frame after every publish. Settings waiting there from a file
    /// ([`Self::keep_for_next_start`]) are put in place first.
    #[must_use]
    pub fn new(storage: Arc<dyn SettingsStorage>, dir: Option<PathBuf>, wake: fn()) -> Self {
        if let Some(dir) = &dir {
            transfer::take_waiting(storage.as_ref(), dir);
        }
        Self {
            storage,
            dir,
            entries: Mutex::new(Vec::new()),
            kept: Mutex::new(Vec::new()),
            more: Mutex::default(),
            above: Mutex::default(),
            left_out: &[],
            vm: Observable::new(SettingsVm::default(), wake),
        }
    }

    /// A service that keeps nothing: every start is at the defaults.
    #[must_use]
    pub fn in_memory(wake: fn()) -> Self {
        Self::new(Arc::new(MemoryStorage::default()), None, wake)
    }

    /// Never shows `left_out`. The values behind those rows stay as they are.
    #[must_use]
    pub const fn without(mut self, left_out: &'static [LeftOut]) -> Self {
        self.left_out = left_out;
        self
    }

    /// Adds `S`'s page, with its value read from storage. A file that cannot be read leaves
    /// the defaults, and says so. A page whose id is taken is not added.
    pub fn register<S: SettingsPage>(&self) {
        let value = self.load::<S>();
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

    /// Keeps `S` with no page of its own, its value read from storage as [`Self::register`]
    /// reads a page's. A page the core builds from it shows it. Keeping `S` twice keeps the
    /// first.
    pub fn keep<S: Setting>(&self) {
        let value = self.load::<S>();
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.iter().any(|kept| kept.is::<S>()) {
            tracing::warn!(key = S::KEY, "setting kept twice; keeping the first");
            return;
        }
        kept.push(Box::new(value));
        drop(kept);
    }

    /// Sets the kept `S` to `value` and writes it to storage.
    /// [`Applied::NotMine`] when `S` is not kept.
    ///
    /// # Errors
    /// [`SettingsError`] when the value could not be written; it is still set until the next
    /// start.
    pub fn set<S: Setting>(&self, value: &S) -> Result<Applied, SettingsError> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(slot) = kept.iter_mut().find_map(|kept| kept.downcast_mut::<S>()) else {
            return Ok(Applied::NotMine);
        };
        if Applied::of(slot, value.clone()) == Applied::Unchanged {
            return Ok(Applied::Unchanged);
        }
        drop(kept);
        if let Some(dir) = &self.dir {
            write(self.storage.as_ref(), dir, value).inspect_err(|error| {
                tracing::warn!(key = S::KEY, %error, "settings.save failed");
            })?;
        }
        tracing::info!(key = S::KEY, "settings.saved");
        Ok(Applied::Changed)
    }

    /// The settings that mean the same on every computer, as a file to take to another one.
    ///
    /// # Errors
    /// [`TransferError::Storage`] when they can't be read, or are not kept at all.
    pub(crate) fn gather(&self) -> Result<Vec<u8>, TransferError> {
        let dir = self.dir.as_deref().ok_or(TransferError::Storage)?;
        transfer::gather(self.storage.as_ref(), dir)
    }

    /// Use the settings in `file`, as [`Self::gather`] made it, from the next start.
    ///
    /// # Errors
    /// [`TransferError`]; nothing changes then.
    pub(crate) fn keep_for_next_start(&self, file: &[u8]) -> Result<(), TransferError> {
        let dir = self.dir.as_deref().ok_or(TransferError::Storage)?;
        transfer::keep_for_next_start(self.storage.as_ref(), dir, file)
    }

    /// `S` as kept in storage, or its default when there is none or it cannot be read.
    fn load<S: Setting>(&self) -> S {
        let Some(dir) = &self.dir else {
            return S::default();
        };
        match read::<S>(self.storage.as_ref(), dir) {
            Ok(Some(read)) => {
                tracing::debug!(key = S::KEY, "settings.load");
                read
            }
            Ok(None) => S::default(),
            Err(error) => {
                tracing::warn!(key = S::KEY, %error, "settings.load failed; using the defaults");
                S::default()
            }
        }
    }

    /// Shows `page`, which the core builds from its other state, in place of the page with
    /// its id. Nothing is published when the page is as already shown.
    pub fn show(&self, page: Page) {
        let mut entries = self.lock();
        if let Some(at) = entries
            .iter()
            .position(|entry| entry.info().id == page.info.id)
        {
            if entries
                .get(at)
                .is_some_and(|entry| entry.info() == page.info && entry.rows() == page.rows)
            {
                return;
            }
            entries.remove(at);
        }
        let at = entries.partition_point(|entry| {
            let info = entry.info();
            (info.order, info.id) < (page.info.order, page.info.id)
        });
        entries.insert(at, Box::new(Shown(page)));
        self.publish(&entries);
        drop(entries);
    }

    /// Shows `rows`, which the core builds from its other state, below `page`'s own, in place
    /// of those the same feature, `from`, showed there before. Their edits are handled before
    /// the service sees them.
    pub fn show_more(&self, page: &'static str, from: &'static str, rows: Vec<Row>) {
        self.show_beside(&self.more, page, from, rows);
    }

    /// As [`Self::show_more`], above `page`'s own.
    pub fn show_above(&self, page: &'static str, from: &'static str, rows: Vec<Row>) {
        self.show_beside(&self.above, page, from, rows);
    }

    fn show_beside(
        &self,
        place: &Beside,
        page: &'static str,
        from: &'static str,
        rows: Vec<Row>,
    ) {
        let entries = self.lock();
        let mut more = place.lock().unwrap_or_else(PoisonError::into_inner);
        let before = more
            .iter()
            .position(|shown| shown.page == page && shown.from == from);
        let before = before.map(|at| more.remove(at).rows).unwrap_or_default();
        let moved = before != rows;
        if !rows.is_empty() {
            // By name, so the order does not hang on which feature was ready first.
            let at = more.partition_point(|shown| (shown.page, shown.from) < (page, from));
            more.insert(at, RowsFrom { page, from, rows });
        }
        drop(more);
        if moved {
            self.publish(&entries);
        }
        drop(entries);
    }

    /// The pages as last published.
    #[must_use]
    pub const fn vm(&self) -> &Observable<SettingsVm> {
        &self.vm
    }

    /// `S`'s current value, for the core's own use of it; `None` when `S` was not registered.
    /// A GUI reads the pages instead, through [`Self::vm`].
    pub(crate) fn value<S: Setting>(&self) -> Option<S> {
        let on_a_page = self
            .lock()
            .iter()
            .find_map(|entry| entry.value().downcast_ref::<S>().cloned());
        on_a_page.or_else(|| {
            self.kept
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find_map(|kept| kept.downcast_ref::<S>().cloned())
        })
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
        let above = self.above.lock().unwrap_or_else(PoisonError::into_inner);
        let more = self.more.lock().unwrap_or_else(PoisonError::into_inner);
        let pages: Arc<[Page]> = entries
            .iter()
            .filter_map(|entry| {
                let info = entry.info();
                let beside = |place: &[RowsFrom]| -> Vec<Row> {
                    let here = place.iter().filter(|shown| shown.page == info.id);
                    here.flat_map(|shown| shown.rows.iter().cloned()).collect()
                };
                let mut rows = beside(&above);
                rows.extend(entry.rows());
                rows.extend(beside(&more));
                without(Page { info, rows }, self.left_out).map(in_language)
            })
            .collect();
        drop(more);
        drop(above);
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
            Some(NotificationPrefs {
                desktop: false,
                ..NotificationPrefs::default()
            })
        );
        assert_eq!(service.value::<SoundPrefs>(), None);
    }

    #[test]
    fn a_kept_value_has_no_page_reads_back_as_set_and_is_there_at_the_next_start() {
        let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
        let dir = Some(PathBuf::from("/data"));
        let service = SettingsService::new(Arc::clone(&storage), dir.clone(), wake);
        service.keep::<NotificationPrefs>();
        assert!(
            service.vm().snapshot().pages.is_empty(),
            "a kept value shows no page of its own"
        );
        assert_eq!(
            service.value::<NotificationPrefs>(),
            Some(NotificationPrefs::default())
        );

        let off = NotificationPrefs {
                desktop: false,
                ..NotificationPrefs::default()
            };
        assert!(matches!(service.set(&off), Ok(Applied::Changed)));
        assert!(matches!(service.set(&off), Ok(Applied::Unchanged)));
        assert_eq!(service.value::<NotificationPrefs>(), Some(off));

        let next_start = SettingsService::new(storage, dir, wake);
        next_start.keep::<NotificationPrefs>();
        assert_eq!(next_start.value::<NotificationPrefs>(), Some(off));
    }

    #[test]
    fn setting_a_value_that_is_not_kept_changes_nothing() {
        let service = SettingsService::in_memory(wake);
        let off = NotificationPrefs {
                desktop: false,
                ..NotificationPrefs::default()
            };
        assert!(matches!(service.set(&off), Ok(Applied::NotMine)));
        assert_eq!(service.value::<NotificationPrefs>(), None);
    }

    fn shown(id: &'static str, order: u16, value: &str) -> Page {
        Page {
            info: PageInfo {
                id,
                title: "Shown",
                group: photon_api::settings::PageGroup::App,
                order,
            },
            rows: vec![Row::value("v", "Value", value)],
        }
    }

    #[test]
    fn features_that_add_rows_to_one_page_keep_each_others() {
        let labels = |service: &SettingsService| -> Vec<&'static str> {
            let pages = service.vm().snapshot();
            let rows = pages.pages.iter().flat_map(|page| page.rows.iter());
            rows.map(|row| row.id).collect()
        };
        let row = |id| vec![Row::value(id, "Value", "x")];
        let service = SettingsService::in_memory(wake);
        service.show(shown("page", 1, "a"));

        service.show_more("page", "second", row("two"));
        service.show_more("page", "first", row("one"));
        service.show_above("page", "third", row("three"));
        assert_eq!(labels(&service), ["three", "v", "one", "two"]);

        service.show_more("page", "second", row("two, again"));
        assert_eq!(labels(&service), ["three", "v", "one", "two, again"]);
        service.show_more("page", "first", Vec::new());
        assert_eq!(labels(&service), ["three", "v", "two, again"]);
    }

    #[test]
    fn a_shown_page_takes_its_place_by_order_and_a_new_one_replaces_it() {
        let service = SettingsService::in_memory(wake);
        service.register::<NotificationPrefs>();
        service.show(shown("first", 1, "a"));
        service.show(shown("first", 1, "b"));
        let pages = service.vm().snapshot();
        let ids: Vec<_> = pages.pages.iter().map(|page| page.info.id).collect();
        assert_eq!(ids, ["first", NotificationPrefs::PAGE.id]);
        assert_eq!(
            pages.pages.first().map(|page| page.rows.clone()),
            Some(vec![Row::value("v", "Value", "b")])
        );
    }

    #[test]
    fn showing_the_same_page_again_publishes_nothing_and_no_edit_changes_it() {
        let service = SettingsService::in_memory(wake);
        service.show(shown("first", 1, "a"));
        let version = service.vm().version();
        service.show(shown("first", 1, "a"));
        assert_eq!(service.vm().version(), version);
        assert!(matches!(
            service.edit("first", "v", &Edit::Action("x")),
            Err(SettingsEditError::UnknownRow { .. })
        ));
    }
}
