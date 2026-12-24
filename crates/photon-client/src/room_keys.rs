//! Writing the room keys to a file, in the format every Matrix client reads.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use matrix_sdk::Client;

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
