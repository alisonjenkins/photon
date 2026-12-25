//! The files in the room of a call, for watching one together.

use photon_client::Media;
use photon_client::SentFile;
use photon_platform::BoxFuture;

use super::ClientPortError;

/// Reads the files of one room. It outlives the borrow of its port, for as long as a call runs.
pub trait CallFiles: Send + Sync {
    /// The file the message `event_id` came with; `None` when it has none, was deleted or
    /// cannot be read.
    fn file_of(
        &self,
        event_id: String,
    ) -> BoxFuture<'static, Result<Option<SentFile>, ClientPortError>>;

    /// All of the bytes behind `media`.
    fn fetch(&self, media: Media) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>>;
}
