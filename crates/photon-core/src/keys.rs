//! Changing the recovery key, and exporting and importing the room keys, served through `KeysApi`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::Observable;
use photon_api::keys::{KeysBusy, KeysNotice, KeysVm};

use crate::request_ui_wake;
use crate::saved_file::write_new;

/// What the export is saved as, or the first free variant of it.
const EXPORT_NAME: &str = "photon-room-keys.txt";

/// What is being done with the keys, and how the last thing ended.
#[derive(Debug)]
pub struct KeysShared {
    vm: Observable<KeysVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Bumped at sign-out, so what the last account asked for says nothing to the next.
    account: u64,
    vm: KeysVm,
}

/// Which account a call was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct For(u64);

impl KeysShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(KeysVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<KeysVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, state: MutexGuard<'_, State>) {
        let shown = state.vm.clone();
        drop(state);
        self.vm.publish(shown);
    }

    /// Start `busy`; `None` while something runs.
    pub fn begin(&self, busy: KeysBusy) -> Option<For> {
        let mut state = self.state();
        if state.vm.busy.is_some() {
            return None;
        }
        state.vm = KeysVm {
            busy: Some(busy),
            notice: None,
        };
        let account = For(state.account);
        let shown = state.vm.clone();
        drop(state);
        self.vm.publish(shown);
        Some(account)
    }

    /// What began for `account` ended.
    pub fn finish(&self, account: For, notice: Option<KeysNotice>) {
        let mut state = self.state();
        if state.account != account.0 {
            return;
        }
        state.vm = KeysVm { busy: None, notice };
        self.publish(state);
    }

    /// Say why nothing was started, unless something runs.
    pub fn refuse(&self, notice: KeysNotice) {
        let mut state = self.state();
        if state.vm.busy.is_none() {
            state.vm.notice = Some(notice);
            self.publish(state);
        }
    }

    pub fn clear_notice(&self) {
        let mut state = self.state();
        if state.vm.notice.take().is_some() {
            self.publish(state);
        }
    }

    /// The account signed out.
    pub fn forget(&self) {
        let mut state = self.state();
        state.account = state.account.wrapping_add(1);
        if state.vm != KeysVm::default() {
            state.vm = KeysVm::default();
            self.publish(state);
        }
    }
}

/// Take a free name in `dir` for the export: an empty file only this user can read, which the
/// export then fills.
pub fn reserve(dir: &Path) -> std::io::Result<PathBuf> {
    let path = write_new(dir, EXPORT_NAME, &[])?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let private = std::fs::Permissions::from_mode(0o600);
        if let Err(error) = std::fs::set_permissions(&path, private) {
            // Some file systems have no permissions; the passphrase still protects the file.
            tracing::warn!(%error, "the key export is readable by other users of this computer");
        }
    }
    Ok(path)
}

/// The name of the file at `path`, to show.
pub fn name_of(path: &Path) -> Arc<str> {
    path.file_name().map_or_else(
        || Arc::from(EXPORT_NAME),
        |name| name.to_string_lossy().into(),
    )
}
