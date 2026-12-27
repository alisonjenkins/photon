//! State delivery (research R4): the core publishes whole snapshots, the GUI reads them.
//!
//! A snapshot is an `Arc`, so reading is a pointer clone and the value is never copied.
//! `version()` lets a GUI skip work when nothing changed. Publishing is the core's job and
//! sits behind feature `implementor`; every publish asks for a UI wake through the `fn()`
//! the core passes in (photon-api cannot name `photon_platform::ui_wake`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

/// One value, replaced whole on every change.
pub struct Observable<T> {
    value: RwLock<Arc<T>>,
    version: AtomicU64,
    // Read only by the publishing half, which exists for the core and for tests.
    #[cfg_attr(not(any(test, feature = "implementor")), allow(dead_code))]
    wake: fn(),
}

impl<T> Observable<T> {
    /// A new observable at version 0. `wake` runs after every publish.
    #[must_use]
    pub fn new(initial: T, wake: fn()) -> Self {
        Self {
            value: RwLock::new(Arc::new(initial)),
            version: AtomicU64::new(0),
            wake,
        }
    }

    /// The current value. A pointer clone: the value itself is not copied.
    #[must_use]
    pub fn snapshot(&self) -> Arc<T> {
        Arc::clone(&self.value.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// How many publishes have happened. Changes whenever the snapshot does.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    /// Replace the value, bump the version and ask for a UI wake. Returns the new version.
    #[cfg(any(test, feature = "implementor"))]
    pub fn publish(&self, value: T) -> u64 {
        let version = {
            let mut slot = self.value.write().unwrap_or_else(PoisonError::into_inner);
            *slot = Arc::new(value);
            let version = self
                .version
                .fetch_add(1, Ordering::AcqRel)
                .saturating_add(1);
            drop(slot);
            version
        };
        (self.wake)();
        version
    }
}

impl<T> std::fmt::Debug for Observable<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Observable")
            .field("version", &self.version())
            .finish_non_exhaustive()
    }
}

/// How many list edits are kept for [`ObservableList::diffs_since`]. A GUI that falls
/// further behind re-reads the snapshot.
pub const MAX_RETAINED_DIFFS: usize = 1024;

/// One edit to an [`ObservableList`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListDiff<T> {
    Insert {
        index: usize,
        item: T,
    },
    Remove {
        index: usize,
    },
    Set {
        index: usize,
        item: T,
    },
    /// The whole list was replaced.
    Reset {
        items: Vec<T>,
    },
}

/// The list edit that was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListOp {
    Insert,
    Remove,
    Set,
}

impl std::fmt::Display for ListOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Insert => "insert",
            Self::Remove => "remove",
            Self::Set => "set",
        })
    }
}

/// Why a list edit was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListError {
    IndexOutOfRange {
        op: ListOp,
        index: usize,
        len: usize,
    },
}

impl std::fmt::Display for ListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IndexOutOfRange { op, index, len } => {
                write!(f, "cannot {op} at index {index} of a list of {len} rows")
            }
        }
    }
}

impl std::error::Error for ListError {}

struct ListInner<T> {
    items: Arc<[T]>,
    version: u64,
    /// `(version after the edit, the edit)`, oldest first.
    log: VecDeque<(u64, ListDiff<T>)>,
}

#[cfg(any(test, feature = "implementor"))]
impl<T> ListInner<T> {
    /// Count `diff` as one more version, and keep it while there is room.
    fn log(&mut self, diff: ListDiff<T>) {
        self.version = self.version.saturating_add(1);
        if matches!(diff, ListDiff::Reset { .. }) {
            // A reader from before it reads the snapshot, which is no longer than the `Reset`.
            self.log.clear();
        }
        self.log.push_back((self.version, diff));
        while self.log.len() > MAX_RETAINED_DIFFS {
            self.log.pop_front();
        }
    }
}

/// A long list whose changes arrive as diffs. Building the next snapshot clones the rows
/// once per edit; readers share the result.
pub struct ObservableList<T> {
    inner: Mutex<ListInner<T>>,
    // Read only by the publishing half, which exists for the core and for tests.
    #[cfg_attr(not(any(test, feature = "implementor")), allow(dead_code))]
    wake: fn(),
}

impl<T: Clone> std::fmt::Debug for ObservableList<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObservableList")
            .field("version", &self.version())
            .finish_non_exhaustive()
    }
}

impl<T: Clone> ObservableList<T> {
    #[must_use]
    pub fn new(initial: Vec<T>, wake: fn()) -> Self {
        Self {
            inner: Mutex::new(ListInner {
                items: initial.into(),
                version: 0,
                log: VecDeque::new(),
            }),
            wake,
        }
    }

    fn lock(&self) -> MutexGuard<'_, ListInner<T>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<[T]> {
        Arc::clone(&self.lock().items)
    }

    #[must_use]
    pub fn version(&self) -> u64 {
        self.lock().version
    }

    /// The edits made after `version`, oldest first; empty when nothing changed. `None`
    /// when the log no longer reaches back that far (or `version` is from the future):
    /// read the snapshot instead.
    #[must_use]
    pub fn diffs_since(&self, version: u64) -> Option<Arc<[ListDiff<T>]>> {
        let inner = self.lock();
        if version > inner.version {
            return None;
        }
        let first_kept = inner
            .log
            .front()
            .map_or(inner.version, |(v, _)| v.saturating_sub(1));
        if version < first_kept {
            return None;
        }
        Some(
            inner
                .log
                .iter()
                .filter(|(v, _)| *v > version)
                .map(|(_, diff)| diff.clone())
                .collect(),
        )
    }

    #[cfg(any(test, feature = "implementor"))]
    fn edit(
        &self,
        diff: ListDiff<T>,
        apply: impl FnOnce(&mut Vec<T>) -> Result<(), ListError>,
    ) -> Result<u64, ListError> {
        let version = {
            let mut inner = self.lock();
            let mut next = inner.items.to_vec();
            apply(&mut next)?;
            inner.items = next.into();
            inner.log(diff);
            let version = inner.version;
            drop(inner);
            version
        };
        (self.wake)();
        Ok(version)
    }

    /// Insert `item` before `index` (`index == len` appends). Returns the new version.
    ///
    /// # Errors
    ///
    /// [`ListError::IndexOutOfRange`] when `index` is past the end.
    #[cfg(any(test, feature = "implementor"))]
    pub fn insert(&self, index: usize, item: T) -> Result<u64, ListError> {
        let row = item.clone();
        self.edit(ListDiff::Insert { index, item }, move |rows| {
            if index > rows.len() {
                return Err(ListError::IndexOutOfRange {
                    op: ListOp::Insert,
                    index,
                    len: rows.len(),
                });
            }
            rows.insert(index, row);
            Ok(())
        })
    }

    /// Remove the row at `index`. Returns the new version.
    ///
    /// # Errors
    ///
    /// [`ListError::IndexOutOfRange`] when there is no such row.
    #[cfg(any(test, feature = "implementor"))]
    pub fn remove(&self, index: usize) -> Result<u64, ListError> {
        self.edit(ListDiff::Remove { index }, move |rows| {
            if index >= rows.len() {
                return Err(ListError::IndexOutOfRange {
                    op: ListOp::Remove,
                    index,
                    len: rows.len(),
                });
            }
            rows.remove(index);
            Ok(())
        })
    }

    /// Replace the row at `index`. Returns the new version.
    ///
    /// # Errors
    ///
    /// [`ListError::IndexOutOfRange`] when there is no such row.
    #[cfg(any(test, feature = "implementor"))]
    pub fn set(&self, index: usize, item: T) -> Result<u64, ListError> {
        let row = item.clone();
        self.edit(ListDiff::Set { index, item }, move |rows| {
            let len = rows.len();
            let slot = rows.get_mut(index).ok_or(ListError::IndexOutOfRange {
                op: ListOp::Set,
                index,
                len,
            })?;
            *slot = row;
            Ok(())
        })
    }

    /// Replace the whole list. Returns the new version.
    #[cfg(any(test, feature = "implementor"))]
    pub fn replace_all(&self, items: Vec<T>) -> u64 {
        let copy = items.clone();
        self.edit(ListDiff::Reset { items }, move |rows| {
            *rows = copy;
            Ok(())
        })
        .unwrap_or_else(|_| self.version())
    }
}

impl<T: Clone + PartialEq> ObservableList<T> {
    /// Make the list equal `items`, logging as few diffs as it can: nothing when they are
    /// equal; one `Remove` and one `Insert` when one row moved, changed or not; one `Set` per
    /// changed row when the length holds and at most half the rows changed; otherwise one
    /// `Reset`. Except after a `Reset`, unchanged rows keep the values they had, so a reader
    /// holding the old snapshot shares them. Wakes the UI once. Returns the new version.
    #[cfg(any(test, feature = "implementor"))]
    pub fn reconcile(&self, items: Vec<T>) -> u64 {
        let mut inner = self.lock();
        if let Some((from, to)) = moved(&inner.items, &items) {
            let mut next = inner.items.to_vec();
            next.remove(from);
            if let Some(item) = items.into_iter().nth(to) {
                next.insert(to, item.clone());
                inner.items = next.into();
                inner.log(ListDiff::Remove { index: from });
                inner.log(ListDiff::Insert { index: to, item });
            }
            let version = inner.version;
            drop(inner);
            (self.wake)();
            return version;
        }
        let changed: Vec<usize> = if inner.items.len() == items.len() {
            inner
                .items
                .iter()
                .zip(&items)
                .enumerate()
                .filter(|(_, (old, new))| old != new)
                .map(|(index, _)| index)
                .collect()
        } else {
            (0..items.len().max(1)).collect()
        };
        if changed.is_empty() {
            return inner.version;
        }
        let diffs = if changed.len() > items.len() / 2 {
            let next: Arc<[T]> = items.clone().into();
            inner.items = next;
            vec![ListDiff::Reset { items }]
        } else {
            let mut next = inner.items.to_vec();
            let mut diffs = Vec::with_capacity(changed.len());
            for (index, item) in items.into_iter().enumerate() {
                if changed.binary_search(&index).is_ok() {
                    if let Some(slot) = next.get_mut(index) {
                        *slot = item.clone();
                    }
                    diffs.push(ListDiff::Set { index, item });
                }
            }
            inner.items = next.into();
            diffs
        };
        for diff in diffs {
            inner.log(diff);
        }
        let version = inner.version;
        drop(inner);
        (self.wake)();
        version
    }
}

/// Where the one row that moved was in `old` and is in `new`, when they are otherwise equal.
/// The row itself may have changed. `None` when it only changed, or more is different.
#[cfg(any(test, feature = "implementor"))]
fn moved<T: PartialEq>(old: &[T], new: &[T]) -> Option<(usize, usize)> {
    if old.len() != new.len() {
        return None;
    }
    let first = old.iter().zip(new).position(|(old, new)| old != new)?;
    let last = old.iter().zip(new).rposition(|(old, new)| old != new)?;
    let (was, is) = (old.get(first..=last)?, new.get(first..=last)?);
    if first == last {
        return None;
    }
    if was.split_last()?.1 == is.split_first()?.1 {
        Some((last, first))
    } else if was.split_first()?.1 == is.split_last()?.1 {
        Some((first, last))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects)]

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Declares a wake function and the counter it bumps, for one test alone: tests run in
    /// parallel, so a counter two tests shared would see the other test's wakes.
    macro_rules! wake_counter {
        ($wakes:ident, $wake:ident) => {
            static $wakes: AtomicUsize = AtomicUsize::new(0);
            fn $wake() {
                $wakes.fetch_add(1, Ordering::SeqCst);
            }
        };
    }
    fn no_wake() {}

    #[test]
    fn publish_bumps_the_version_and_replaces_the_snapshot() {
        let obs = Observable::new(1_u32, no_wake);
        assert_eq!(obs.version(), 0);
        assert_eq!(*obs.snapshot(), 1);
        assert_eq!(obs.publish(2), 1);
        assert_eq!(obs.version(), 1);
        assert_eq!(*obs.snapshot(), 2);
    }

    #[test]
    fn snapshots_share_one_allocation_and_never_clone_the_value() {
        struct NoClone(u8);
        let obs = Observable::new(NoClone(7), no_wake);
        let a = obs.snapshot();
        let b = obs.snapshot();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(a.0, 7);
    }

    #[test]
    fn an_old_snapshot_survives_a_publish() {
        let obs = Observable::new(String::from("old"), no_wake);
        let held = obs.snapshot();
        obs.publish(String::from("new"));
        assert_eq!(&*held, "old");
        assert_eq!(&*obs.snapshot(), "new");
    }

    #[test]
    fn publish_requests_a_ui_wake_once() {
        wake_counter!(WAKES_PUBLISH, wake_publish);
        let obs = Observable::new(0_u8, wake_publish);
        let before = WAKES_PUBLISH.load(Ordering::SeqCst);
        obs.publish(1);
        assert_eq!(WAKES_PUBLISH.load(Ordering::SeqCst), before + 1);
    }

    #[test]
    fn list_edits_bump_the_version_and_share_the_snapshot() {
        let list = ObservableList::new(vec![1_u8, 2], no_wake);
        let a = list.snapshot();
        assert!(Arc::ptr_eq(&a, &list.snapshot()));
        assert_eq!(list.insert(1, 9), Ok(1));
        assert_eq!(&*list.snapshot(), &[1, 9, 2]);
        assert_eq!(&*a, &[1, 2]);
    }

    #[test]
    fn list_diffs_since_a_version_replay_to_the_current_list() {
        let list = ObservableList::new(vec![1_u8, 2, 3], no_wake);
        let seen = list.version();
        assert_eq!(list.set(0, 10), Ok(1));
        assert_eq!(list.remove(1), Ok(2));
        assert_eq!(list.insert(0, 5), Ok(3));
        let diffs = list.diffs_since(seen);
        assert_eq!(
            diffs.as_deref(),
            Some(
                &[
                    ListDiff::Set { index: 0, item: 10 },
                    ListDiff::Remove { index: 1 },
                    ListDiff::Insert { index: 0, item: 5 },
                ][..]
            )
        );
        assert_eq!(&*list.snapshot(), &[5, 10, 3]);
    }

    #[test]
    fn list_diffs_since_the_current_version_are_empty() {
        let list = ObservableList::new(vec![1_u8], no_wake);
        list.insert(0, 0).ok();
        let diffs = list.diffs_since(list.version());
        assert_eq!(diffs.as_deref(), Some(&[][..]));
    }

    #[test]
    fn list_diffs_older_than_the_log_are_unavailable() {
        let list = ObservableList::new(vec![0_u32], no_wake);
        for n in 0..(MAX_RETAINED_DIFFS + 5) {
            list.set(0, u32::try_from(n).unwrap_or(0)).ok();
        }
        assert!(list.diffs_since(0).is_none());
        assert!(list.diffs_since(list.version()).is_some());
    }

    #[test]
    fn list_diffs_from_a_future_version_are_unavailable() {
        let list = ObservableList::new(vec![0_u8], no_wake);
        assert!(list.diffs_since(list.version() + 1).is_none());
    }

    #[test]
    fn replace_all_is_one_reset_diff() {
        let list = ObservableList::new(vec![1_u8], no_wake);
        let seen = list.version();
        list.replace_all(vec![4, 5]);
        assert_eq!(
            list.diffs_since(seen).as_deref(),
            Some(&[ListDiff::Reset { items: vec![4, 5] }][..])
        );
    }

    #[test]
    fn reconciling_one_changed_row_is_one_set_and_keeps_the_other_rows() {
        let list =
            ObservableList::new(vec![Arc::<str>::from("a"), "b".into(), "c".into()], no_wake);
        let before = list.snapshot();
        let seen = list.version();
        list.reconcile(vec!["a".into(), "B".into(), "c".into()]);
        assert_eq!(
            list.diffs_since(seen).as_deref(),
            Some(
                &[ListDiff::Set {
                    index: 1,
                    item: Arc::from("B")
                }][..]
            )
        );
        let after = list.snapshot();
        let kept: Vec<bool> = before
            .iter()
            .zip(after.iter())
            .map(|(old, new)| Arc::ptr_eq(old, new))
            .collect();
        assert_eq!(kept, [true, false, true]);
    }

    #[test]
    fn reconciling_an_equal_list_changes_nothing_and_does_not_wake() {
        wake_counter!(WAKES_LIST, wake_list);
        let list = ObservableList::new(vec![1_u8, 2], wake_list);
        let before = list.snapshot();
        let wakes = WAKES_LIST.load(Ordering::SeqCst);
        assert_eq!(list.reconcile(vec![1, 2]), 0);
        assert!(Arc::ptr_eq(&before, &list.snapshot()));
        assert_eq!(WAKES_LIST.load(Ordering::SeqCst), wakes);
    }

    #[test]
    fn reconciling_several_changes_wakes_once_and_replays() {
        wake_counter!(WAKES_LIST, wake_list);
        let list = ObservableList::new(vec![1_u8, 2, 3, 4, 5], wake_list);
        let seen = list.version();
        let wakes = WAKES_LIST.load(Ordering::SeqCst);
        assert_eq!(list.reconcile(vec![1, 20, 3, 40, 5]), 2);
        assert_eq!(WAKES_LIST.load(Ordering::SeqCst), wakes + 1);
        assert_eq!(
            list.diffs_since(seen).as_deref(),
            Some(
                &[
                    ListDiff::Set { index: 1, item: 20 },
                    ListDiff::Set { index: 3, item: 40 },
                ][..]
            )
        );
        assert_eq!(&*list.snapshot(), &[1, 20, 3, 40, 5]);
    }

    #[test]
    fn reconciling_a_new_length_or_mostly_new_rows_is_one_reset() {
        let list = ObservableList::new(vec![1_u8, 2], no_wake);
        let seen = list.version();
        list.reconcile(vec![1, 2, 3]);
        assert_eq!(
            list.diffs_since(seen).as_deref(),
            Some(
                &[ListDiff::Reset {
                    items: vec![1, 2, 3]
                }][..]
            )
        );
        let seen = list.version();
        list.reconcile(vec![7, 8, 3]);
        assert_eq!(
            list.diffs_since(seen).as_deref(),
            Some(
                &[ListDiff::Reset {
                    items: vec![7, 8, 3]
                }][..]
            )
        );
    }

    /// Reconciles `old` into `new`, and gives the diffs that took it there.
    fn diffs_of(old: &[u8], new: &[u8]) -> Vec<ListDiff<u8>> {
        let list = ObservableList::new(old.to_vec(), no_wake);
        list.reconcile(new.to_vec());
        assert_eq!(&*list.snapshot(), new);
        list.diffs_since(0).map(|diffs| diffs.to_vec()).unwrap_or_default()
    }

    #[test]
    fn reconciling_one_moved_row_takes_it_out_and_puts_it_back_even_when_it_changed() {
        let moved = |from, to, item| {
            [ListDiff::Remove { index: from }, ListDiff::Insert { index: to, item }]
        };
        assert_eq!(diffs_of(&[1, 2, 3, 4, 5], &[1, 4, 2, 3, 5]), moved(3, 1, 4));
        assert_eq!(diffs_of(&[1, 2, 3, 4, 5], &[1, 40, 2, 3, 5]), moved(3, 1, 40));
        assert_eq!(diffs_of(&[1, 2, 3, 4, 5], &[2, 3, 4, 10, 5]), moved(0, 3, 10));
        assert_eq!(diffs_of(&[1, 2, 3], &[1, 20, 3]), [ListDiff::Set { index: 1, item: 20 }]);
    }

    #[test]
    fn a_reset_lets_go_of_the_edits_before_it() {
        let list = ObservableList::new(vec![1_u8, 2], no_wake);
        list.reconcile(vec![1, 3]);
        let before = list.version();
        list.reconcile(vec![7, 8, 9]);
        assert!(list.diffs_since(0).is_none(), "a reader this far behind reads the snapshot");
        let reset = ListDiff::Reset { items: vec![7, 8, 9] };
        assert_eq!(list.diffs_since(before).as_deref(), Some(&[reset][..]));
    }

    #[test]
    fn out_of_range_edits_name_the_operation_and_leave_the_list_alone() {
        let list = ObservableList::new(vec![1_u8], no_wake);
        let version = list.version();
        assert_eq!(
            list.remove(3),
            Err(ListError::IndexOutOfRange {
                op: ListOp::Remove,
                index: 3,
                len: 1
            })
        );
        assert_eq!(
            list.insert(2, 0),
            Err(ListError::IndexOutOfRange {
                op: ListOp::Insert,
                index: 2,
                len: 1
            })
        );
        assert_eq!(
            list.set(1, 0),
            Err(ListError::IndexOutOfRange {
                op: ListOp::Set,
                index: 1,
                len: 1
            })
        );
        assert_eq!(list.version(), version);
    }

    #[test]
    fn list_edits_request_a_ui_wake() {
        wake_counter!(WAKES_LIST, wake_list);
        let list = ObservableList::new(vec![1_u8], wake_list);
        let before = WAKES_LIST.load(Ordering::SeqCst);
        list.insert(0, 0).ok();
        list.replace_all(vec![]);
        assert_eq!(WAKES_LIST.load(Ordering::SeqCst), before + 2);
    }

    #[test]
    fn a_failed_list_edit_does_not_wake() {
        wake_counter!(WAKES, wake);
        let list = ObservableList::new(vec![1_u8], wake);
        list.remove(9).ok();
        assert_eq!(WAKES.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn inserting_at_the_length_appends() {
        let list = ObservableList::new(vec![1_u8], no_wake);
        assert_eq!(list.insert(1, 2), Ok(1));
        assert_eq!(&*list.snapshot(), &[1, 2]);
    }

    #[test]
    fn an_edit_log_of_exactly_the_cap_keeps_every_diff() {
        let list = ObservableList::new(vec![0_u32], no_wake);
        for n in 0..MAX_RETAINED_DIFFS {
            list.set(0, u32::try_from(n).unwrap_or(0)).ok();
        }
        let kept = list.diffs_since(0);
        assert_eq!(kept.map(|diffs| diffs.len()), Some(MAX_RETAINED_DIFFS));

        list.set(0, 9).ok();
        assert!(list.diffs_since(0).is_none());
        let kept = list.diffs_since(1);
        assert_eq!(kept.map(|diffs| diffs.len()), Some(MAX_RETAINED_DIFFS));
    }

    #[test]
    fn a_reconcile_log_of_exactly_the_cap_keeps_every_diff() {
        let list = ObservableList::new(vec![0_u32, 0, 0, 0], no_wake);
        for n in 1..=MAX_RETAINED_DIFFS {
            list.reconcile(vec![u32::try_from(n).unwrap_or(0), 0, 0, 0]);
        }
        let kept = list.diffs_since(0);
        assert_eq!(kept.map(|diffs| diffs.len()), Some(MAX_RETAINED_DIFFS));

        list.reconcile(vec![0, 0, 0, 0]);
        assert!(list.diffs_since(0).is_none());
        let kept = list.diffs_since(1);
        assert_eq!(kept.map(|diffs| diffs.len()), Some(MAX_RETAINED_DIFFS));
    }

    #[test]
    fn debug_names_the_observable_and_its_version_but_not_its_value() {
        let obs = Observable::new(String::from("hello secret room"), no_wake);
        obs.publish(String::from("hello secret room"));
        let text = format!("{obs:?}");
        assert!(text.contains("Observable"), "{text}");
        assert!(text.contains("version: 1"), "{text}");
        assert!(!text.contains("secret"), "{text}");
    }

    #[test]
    fn debug_names_the_list_and_its_version_but_not_its_rows() {
        let list = ObservableList::new(vec![String::from("hello secret row")], no_wake);
        list.insert(1, String::from("another secret row")).ok();
        let text = format!("{list:?}");
        assert!(text.contains("ObservableList"), "{text}");
        assert!(text.contains("version: 1"), "{text}");
        assert!(!text.contains("secret"), "{text}");
    }

    #[test]
    fn list_operations_display_their_names() {
        assert_eq!(ListOp::Insert.to_string(), "insert");
        assert_eq!(ListOp::Remove.to_string(), "remove");
        assert_eq!(ListOp::Set.to_string(), "set");
    }

    #[test]
    fn a_list_error_names_the_operation_index_and_length() {
        let error = ListError::IndexOutOfRange {
            op: ListOp::Remove,
            index: 7,
            len: 3,
        };
        assert_eq!(
            error.to_string(),
            "cannot remove at index 7 of a list of 3 rows"
        );
    }
}
