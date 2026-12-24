//! Writing the room keys to a file, and reading them from one, in the format every Matrix client reads.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use matrix_sdk::Client;
use matrix_sdk::encryption::KeyExportError;
use matrix_sdk::encryption::RoomKeyImportError;

use crate::{CorrelationId, RecoveryKey};

/// Write the keys of every message this session can read, or only of those in `room`, to
/// `path`, behind `passphrase`. A file that is there is overwritten. Returns how many keys the
/// file holds.
///
/// # Errors
/// The SDK's error when the keys cannot be read or the file cannot be written.
#[tracing::instrument(name = "room_keys.export", skip_all, fields(session_id = %session_id))]
pub async fn export(
    client: &Client,
    session_id: &CorrelationId,
    path: PathBuf,
    passphrase: &RecoveryKey,
    room: Option<&str>,
) -> Result<usize, matrix_sdk::Error> {
    let room = room.map(ToOwned::to_owned);
    let written = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&written);
    client
        .encryption()
        .export_room_keys(path, passphrase.expose(), move |key| {
            let wanted = room.as_deref().is_none_or(|room| key.room_id() == room);
            if wanted {
                counted.fetch_add(1, Ordering::Relaxed);
            }
            wanted
        })
        .await?;
    Ok(written.load(Ordering::Relaxed))
}

/// The largest file read. The keys of a hundred thousand conversations fit in it.
const MOST_BYTES: u64 = 256 * 1024 * 1024;

/// What an import found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Imported {
    /// The keys this session did not have, or had for fewer messages.
    pub new: usize,
    pub total: usize,
}

/// Why a file was not imported. None of its keys were taken.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the file is not an export of room keys")]
    NotAnExport(#[source] KeyExportError),
    #[error("the file is larger than any export of room keys")]
    TooLarge,
    #[error("the passphrase does not open the file")]
    WrongPassphrase,
    #[error("the file could not be read")]
    Read(#[source] std::io::Error),
    #[error("the keys could not be imported")]
    Import(#[source] RoomKeyImportError),
}

/// Read the room keys in the file at `path`, which `passphrase` opens, into this session. The
/// ones it has already stay as they are.
///
/// # Errors
/// [`ImportError`].
#[tracing::instrument(name = "room_keys.import", skip_all, fields(session_id = %session_id))]
pub async fn import(
    client: &Client,
    session_id: &CorrelationId,
    path: PathBuf,
    passphrase: &RecoveryKey,
) -> Result<Imported, ImportError> {
    let file = tokio::fs::metadata(&path).await.map_err(ImportError::Read)?;
    if file.len() > MOST_BYTES {
        return Err(ImportError::TooLarge);
    }
    let found = client
        .encryption()
        .import_room_keys(path, passphrase.expose())
        .await
        .map_err(|error| match error {
            RoomKeyImportError::Export(KeyExportError::InvalidMac) => ImportError::WrongPassphrase,
            RoomKeyImportError::Export(KeyExportError::Io(error)) => {
                // What is not text is no export either.
                if error.kind() == std::io::ErrorKind::InvalidData {
                    ImportError::NotAnExport(KeyExportError::Io(error))
                } else {
                    ImportError::Read(error)
                }
            }
            RoomKeyImportError::Export(error) => ImportError::NotAnExport(error),
            error => ImportError::Import(error),
        })?;
    tracing::info!(
        new = found.imported_count,
        total = found.total_count,
        "room keys imported"
    );
    Ok(Imported {
        new: found.imported_count,
        total: found.total_count,
    })
}
