//! One Photon per store: two processes on one matrix-sdk store would share its sqlite state
//! and crypto store, which can corrupt Olm and Megolm sessions and upload one-time keys twice.
//!
//! The lock is an advisory lock on a file beside the store, never inside it: signing out
//! deletes the store's folder, and a lock file deleted while held would let a second process
//! lock a new file of the same name. The file is never deleted; the lock ends with the
//! process, or when the [`StoreLock`] drops.
//!
//! The browser keeps its store in `IndexedDB`, which has no such lock here, so only the error
//! type exists there.

#[cfg(not(target_arch = "wasm32"))]
use std::fs::{File, OpenOptions, TryLockError};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

use photon_text::tr;

/// How long a held lock may take to come free. Windows can release a closed program's locks
/// only some time after it has gone, so a Photon started again at once would be refused.
/// Elsewhere they go with the process, and a second start should hand over without a wait.
#[cfg(not(target_arch = "wasm32"))]
const PATIENCE: Duration = if cfg!(windows) {
    Duration::from_secs(2)
} else {
    Duration::ZERO
};

#[cfg(not(target_arch = "wasm32"))]
const RETRY_EVERY: Duration = Duration::from_millis(50);

/// Why the store could not be locked for this process.
#[derive(Debug, thiserror::Error)]
pub enum StoreLockError {
    #[error(
        "{}",
        tr!(
            "Another Photon is already running with this account's data (locked at {path}). Close it and start Photon again.",
            path = path.display()
        )
    )]
    AlreadyRunning { path: PathBuf },
    #[error("{}", tr!("Photon could not lock its data at {path}", path = path.display()))]
    Lock {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// The store's lock, held while this value lives.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct StoreLock {
    // Held only for its lock, which the file's closing releases.
    _file: File,
    path: PathBuf,
}

/// The lock file for the store at `store`: beside it, named after it.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn lock_path_for(store: &Path) -> PathBuf {
    store.with_extension("lock")
}

#[cfg(not(target_arch = "wasm32"))]
impl StoreLock {
    /// Lock the store at `store` for this process.
    ///
    /// # Errors
    /// [`StoreLockError::AlreadyRunning`] when another process, or another [`StoreLock`] in
    /// this one, holds it; [`StoreLockError::Lock`] when the lock file cannot be made or
    /// locked.
    #[tracing::instrument(name = "core.store_lock", skip_all)]
    pub fn acquire(store: &Path) -> Result<Self, StoreLockError> {
        Self::acquire_within(store, PATIENCE)
    }

    fn acquire_within(store: &Path, patience: Duration) -> Result<Self, StoreLockError> {
        let path = lock_path_for(store);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| StoreLockError::Lock {
                path: path.clone(),
                source,
            })?;
        }
        // Never truncated: another process may hold the lock on this file.
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|source| StoreLockError::Lock {
                path: path.clone(),
                source,
            })?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    tracing::info!(waited = ?started.elapsed(), "locked the store for this process");
                    return Ok(Self { _file: file, path });
                }
                Err(TryLockError::WouldBlock) if started.elapsed() < patience => {
                    std::thread::sleep(RETRY_EVERY);
                }
                Err(TryLockError::WouldBlock) => {
                    tracing::warn!("another Photon holds the store's lock");
                    return Err(StoreLockError::AlreadyRunning { path });
                }
                Err(TryLockError::Error(source)) => {
                    return Err(StoreLockError::Lock { path, source });
                }
            }
        }
    }

    /// Where the lock file is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn store_in(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("photon").join("store")
    }

    #[test]
    fn a_second_lock_on_the_same_store_is_refused_as_another_photon_running() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        let _first = StoreLock::acquire(&store).expect("the first lock was refused");

        let second = StoreLock::acquire(&store);

        assert!(
            matches!(&second, Err(StoreLockError::AlreadyRunning { path }) if *path == lock_path_for(&store)),
            "the second lock was not refused as another Photon running: {second:?}"
        );
    }

    #[test]
    fn the_store_locks_again_once_the_first_lock_drops() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        let first = StoreLock::acquire(&store).expect("the first lock was refused");
        drop(first);

        let again = StoreLock::acquire(&store);

        assert!(again.is_ok(), "the store did not lock again: {again:?}");
    }

    #[test]
    fn a_lock_that_comes_free_while_waiting_is_taken() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        let first = StoreLock::acquire(&store).expect("the first lock was refused");
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(first);
        });

        let again = StoreLock::acquire_within(&store, Duration::from_secs(30));

        closing.join().expect("the first holder panicked");
        assert!(again.is_ok(), "the store did not lock again: {again:?}");
    }

    #[test]
    fn the_lock_file_sits_beside_the_store_not_in_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);

        let lock = StoreLock::acquire(&store).expect("the lock was refused");

        assert_eq!(lock.path(), dir.path().join("photon").join("store.lock"));
        assert!(
            lock.path().is_file(),
            "no lock file at {}",
            lock.path().display()
        );
    }

    #[test]
    fn locking_a_store_whose_folder_was_deleted_keeps_the_lock_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_in(&dir);
        std::fs::create_dir_all(&store).expect("store dir");
        let _lock = StoreLock::acquire(&store).expect("the lock was refused");

        std::fs::remove_dir_all(&store).expect("sign-out wipe");
        let second = StoreLock::acquire(&store);

        assert!(
            matches!(second, Err(StoreLockError::AlreadyRunning { .. })),
            "deleting the store's folder released the lock: {second:?}"
        );
    }
}
