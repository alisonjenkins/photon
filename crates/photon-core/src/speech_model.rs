//! Fetching the model that turns speech into words, for the captions of calls and the text of
//! voice messages.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use photon_platform::captions::{Captioner, ModelPart};

use crate::client_port::FileFetcher;
use crate::model_parts::Progress;
use crate::model_parts::bytes_of;
use crate::model_parts::fetch_parts;

/// The model as it is kept on this computer.
pub struct SpeechModel {
    files: Arc<dyn Captioner>,
    /// It is on its way. A second fetch would write to the same files.
    fetching: AtomicBool,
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
        let begin = |part: &ModelPart| self.files.begin(part);
        fetch_parts(get, &self.files.missing(), &begin, &progress)
            .await
            .inspect_err(|reason| tracing::warn!(%reason, "the speech model was not fetched"))?;
        tracing::info!("the speech model is here");
        Ok(())
    }
}

/// Lets the next fetch begin, also when this one is given up halfway.
struct Done<'a>(&'a AtomicBool);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
