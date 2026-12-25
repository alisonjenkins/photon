//! Fetching the model that turns speech into words, for the captions of calls and the text of
//! voice messages.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::captions::{Captioner, ModelPart, PartWriter};

use crate::client_port::FileFetcher;

/// Told how many percent of the model are here; `false` once it is not wanted any more.
pub type Progress = Arc<dyn Fn(u8) -> bool + Send + Sync>;

/// The model as it is kept on this computer.
pub struct SpeechModel {
    files: Arc<dyn Captioner>,
    /// It is on its way. A second fetch would write to the same files.
    fetching: AtomicBool,
}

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

impl SpeechModel {
    pub const fn new(files: Arc<dyn Captioner>) -> Self {
        Self {
            files,
            fetching: AtomicBool::new(false),
        }
    }

    /// How many bytes of it are not here; 0 once it is whole.
    pub fn missing_bytes(&self) -> u64 {
        bytes_of(&self.files.missing())
    }

    /// Fetches what is missing with `get`.
    ///
    /// # Errors
    /// The reason, in words for the user, when it did not come.
    pub async fn fetch(&self, get: &FileFetcher, progress: Progress) -> Result<(), String> {
        if self.fetching.swap(true, Ordering::AcqRel) {
            return Err("the speech model is on its way already".to_owned());
        }
        let _done = Done(&self.fetching);
        let missing = self.files.missing();
        let all = bytes_of(&missing);
        let mut here = 0;
        for part in missing {
            let fetched = self.fetch_part(get, &part, (here, all), &progress).await;
            if let Err(reason) = fetched {
                tracing::warn!(part = %part.name, %reason, "the speech model was not fetched");
                return Err(reason);
            }
            here = here.saturating_add(part.bytes);
        }
        tracing::info!("the speech model is here");
        Ok(())
    }

    async fn fetch_part(
        &self,
        get: &FileFetcher,
        part: &ModelPart,
        (here, all): (u64, u64),
        progress: &Progress,
    ) -> Result<(), String> {
        let fetch = Arc::new(Mutex::new(Fetch {
            progress: Arc::clone(progress),
            writer: Some(self.files.begin(part)?),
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
        Fetch::finish(&fetch, got.map_err(|error| error.to_string()))
    }
}

/// Lets the next fetch begin, also when this one is given up halfway.
struct Done<'a>(&'a AtomicBool);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn bytes_of(parts: &[ModelPart]) -> u64 {
    parts.iter().map(|part| part.bytes).sum()
}
