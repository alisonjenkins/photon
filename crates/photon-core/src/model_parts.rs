//! Fetching the files of a model that runs on this computer, such as the one for captions.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_platform::captions::ModelPart;
use photon_platform::captions::PartWriter;

use crate::client_port::ClientPortError;
use crate::client_port::FileFetcher;

/// Told how many percent of the model are here; `false` once it is not wanted any more.
pub type Progress = Arc<dyn Fn(u8) -> bool + Send + Sync>;

/// Makes room for a part.
pub type Begin<'a> = dyn Fn(&ModelPart) -> Result<Box<dyn PartWriter>, String> + Send + Sync + 'a;

/// One part of the model on its way.
struct Fetch {
    progress: Progress,
    writer: Option<Box<dyn PartWriter>>,
    /// Bytes of the model that are here, and of all of it.
    here: u64,
    all: u64,
    failed: Option<String>,
}

impl Fetch {
    /// Keeps `bytes`; `false` when no more are wanted.
    fn take(&mut self, bytes: &[u8]) -> bool {
        let Some(writer) = &mut self.writer else {
            return false;
        };
        if let Err(reason) = writer.write(bytes) {
            self.failed = Some(reason);
            return false;
        }
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.here = self.here.saturating_add(count);
        let percent = self.here.saturating_mul(100).checked_div(self.all);
        let percent = percent.and_then(|percent| u8::try_from(percent).ok());
        (self.progress)(percent.unwrap_or(100))
    }

    /// Keeps the part, unless it did not come or could not be written.
    fn finish(this: &Mutex<Self>, got: Result<(), String>) -> Result<(), String> {
        let mut fetch = this.lock().unwrap_or_else(PoisonError::into_inner);
        let (failed, writer) = (fetch.failed.take(), fetch.writer.take());
        drop(fetch);
        failed.map_or(got, Err)?;
        writer.map_or(Ok(()), PartWriter::finish)
    }
}

/// Fetches `missing` with `get`, one part after the other, into what `begin` makes for each.
///
/// # Errors
/// The reason, in words for the user, when a part did not come.
pub async fn fetch_parts(
    get: &FileFetcher,
    missing: &[ModelPart],
    begin: &Begin<'_>,
    progress: &Progress,
) -> Result<(), String> {
    let all = bytes_of(missing);
    let mut here = 0;
    for part in missing {
        let fetch = Arc::new(Mutex::new(Fetch {
            progress: Arc::clone(progress),
            writer: Some(begin(part)?),
            here,
            all,
            failed: None,
        }));
        let taker = Arc::clone(&fetch);
        let take = move |bytes: &[u8]| {
            let mut fetch = taker.lock().unwrap_or_else(PoisonError::into_inner);
            fetch.take(bytes)
        };
        let got = get(part.url.clone(), Box::new(take)).await;
        Fetch::finish(&fetch, got.map_err(|error| why(&error))).inspect_err(|reason| {
            tracing::warn!(part = %part.name, %reason, "a part of a model did not come");
        })?;
        here = here.saturating_add(part.bytes);
    }
    Ok(())
}

/// Why a file did not come, in words for the user: what the server or the network did, which
/// the error itself leaves to its source.
fn why(error: &ClientPortError) -> String {
    let source = std::error::Error::source(error);
    source.map_or_else(|| error.to_string(), |source| format!("the download failed: {source}"))
}

pub fn bytes_of(parts: &[ModelPart]) -> u64 {
    parts.iter().map(|part| part.bytes).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_said_what_the_server_did() {
        let error = ClientPortError::Failed {
            operation: "Fetching a file",
            source: "the server answered 429".into(),
        };
        assert_eq!(why(&error), "the download failed: the server answered 429");
        let error = ClientPortError::NotSignedIn;
        assert_eq!(why(&error), error.to_string());
    }
}
