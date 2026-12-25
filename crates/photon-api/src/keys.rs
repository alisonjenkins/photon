//! Looking after the account's keys (parity row A3): change the recovery key, and export the
//! room keys to a file another client can read, or import such a file.
//!
//! Neither secret enters the view-model. A new recovery key comes back from
//! [`KeysApi::change_recovery_key`] and the caller shows it once.

use photon_text::tr;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::RoomId;
use crate::encryption::RecoveryKey;
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignedIn};

/// What is being done with the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeysBusy {
    ChangingRecoveryKey,
    Exporting,
    Importing,
}

impl fmt::Display for KeysBusy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ChangingRecoveryKey => tr!("Changing your recovery key…"),
            Self::Exporting => tr!("Exporting your room keys…"),
            Self::Importing => tr!("Importing room keys…"),
        })
    }
}

/// How the last thing done with the keys ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeysNotice {
    /// The room keys are in the Downloads folder, in the file of this name.
    Exported {
        name: Arc<str>,
    },
    /// The recovery key was not changed, so the old one still works.
    ChangeFailed,
    /// Recovery is not on, or this session lacks its keys, so there is no key to change.
    NoRecovery,
    PassphraseMissing,
    PassphrasesDiffer,
    /// This build has no folder to put a file in.
    NoFolder,
    ExportFailed,
    /// A file with `total` keys was read, of which this session lacked `new`.
    Imported {
        new: usize,
        total: usize,
    },
    /// The file to import needs its passphrase.
    FilePassphraseMissing,
    NotAnExport,
    WrongPassphrase,
    ImportFailed,
    /// This session has no key of the room to export.
    NothingToExport,
}

impl KeysNotice {
    /// Whether it says that something went wrong.
    #[must_use]
    pub const fn is_failure(&self) -> bool {
        !matches!(self, Self::Exported { .. } | Self::Imported { .. })
    }
}

impl fmt::Display for KeysNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Exported { name } => {
                return write!(f, "{}", tr!("Saved {name} to Downloads. Keep its passphrase safe.", name = name));
            }
            Self::Imported { total: 0, .. } => tr!("That file holds no room keys."),
            Self::Imported { new: 0, .. } => {
                tr!("This session already had every key in that file.")
            }
            Self::Imported { new, total } => {
                return write!(
                    f,
                    "{}", tr!("Imported {new} of {total} room keys. The messages they open appear soon.", new = new, total = total)
                );
            }
            Self::FilePassphraseMissing => tr!("Type the passphrase the file was saved with."),
            Self::NotAnExport => tr!("That file is not an export of room keys."),
            Self::WrongPassphrase => tr!("That passphrase does not open the file."),
            Self::ImportFailed => tr!("The room keys could not be imported. The log has details."),
            Self::ChangeFailed => tr!("The recovery key could not be changed. The log has details."),
            Self::NoRecovery => {
                tr!("This session has no recovery key to change. Set up or restore the key backup first.")
            }
            Self::PassphraseMissing => tr!("Choose a passphrase to protect the file."),
            Self::PassphrasesDiffer => tr!("The two passphrases are not the same."),
            Self::NoFolder => tr!("This version of Photon cannot save files."),
            Self::NothingToExport => tr!("This session has no keys of that room, so nothing was saved."),
            Self::ExportFailed => tr!("The room keys could not be exported. The log has details."),
        })
    }
}

/// What the core publishes about looking after the keys. Holds no key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeysVm {
    /// Something runs; anything else waits for it.
    pub busy: Option<KeysBusy>,
    pub notice: Option<KeysNotice>,
}

/// What the core offers for looking after the account's keys.
pub trait KeysApi: Sized {
    fn keys(&self) -> &Observable<KeysVm>;

    /// Replace the recovery key, optionally behind a passphrase. The old key stops working,
    /// and the one returned is the only copy. `None` when something else runs, or there is no
    /// recovery key to change, which the notice then says.
    fn change_recovery_key(
        &self,
        session: &Session<SignedIn>,
        passphrase: Option<RecoveryKey>,
    ) -> Option<BoxFuture<Option<RecoveryKey>>>;

    /// Save the keys of every message this session can read, or only of those in `room`, to the
    /// Downloads folder, behind `passphrase`, typed a second time as `again`. `None` when something else runs, or the
    /// passphrases will not do, which the notice then says.
    fn export_room_keys(
        &self,
        session: &Session<SignedIn>,
        passphrase: RecoveryKey,
        again: &RecoveryKey,
        room: Option<&RoomId>,
    ) -> Option<BoxFuture<()>>;

    /// Read the room keys in `file`, which another Matrix client may have written, with the
    /// passphrase it was saved with. `None` when something else runs, or the passphrase is
    /// empty, which the notice then says.
    fn import_room_keys(
        &self,
        session: &Session<SignedIn>,
        file: PathBuf,
        passphrase: RecoveryKey,
    ) -> Option<BoxFuture<()>>;

    /// The user has read the notice.
    fn clear_keys_notice(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_saved_file_is_no_failure() {
        let saved = KeysNotice::Exported {
            name: Arc::from("photon-room-keys.txt"),
        };
        assert!(!saved.is_failure());
        assert!(saved.to_string().contains("photon-room-keys.txt"));
        assert!(KeysNotice::ExportFailed.is_failure());
    }

    #[test]
    fn an_import_says_how_many_keys_were_new() {
        let said = |new, total| KeysNotice::Imported { new, total }.to_string();
        assert!(said(3, 12).starts_with("Imported 3 of 12 room keys."));
        assert!(said(0, 12).contains("already had"));
        assert!(said(0, 0).contains("no room keys"));
        assert!(!KeysNotice::Imported { new: 0, total: 0 }.is_failure());
    }
}
