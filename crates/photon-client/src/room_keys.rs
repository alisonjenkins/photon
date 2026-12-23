//! Writing the room keys to a file, in the format every Matrix client reads.

use std::path::PathBuf;

use matrix_sdk::Client;

use crate::{CorrelationId, RecoveryKey};

/// Write the keys of every message this session can read to `path`, behind `passphrase`. A
/// file that is there is overwritten.
///
/// # Errors
/// The SDK's error when the keys cannot be read or the file cannot be written.
#[tracing::instrument(name = "room_keys.export", skip_all, fields(session_id = %session_id))]
pub async fn export(
    client: &Client,
    session_id: &CorrelationId,
    path: PathBuf,
    passphrase: &RecoveryKey,
) -> Result<(), matrix_sdk::Error> {
    client
        .encryption()
        .export_room_keys(path, passphrase.expose(), |_| true)
        .await
}
