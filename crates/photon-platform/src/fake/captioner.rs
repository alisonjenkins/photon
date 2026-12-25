//! A captioner that hears nothing by itself.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::captions::{CaptionNews, Captioner, ModelPart, PartWriter, TellCaptions};

/// A [`Captioner`] for tests. It writes down what it is told was said.
#[derive(Debug, Clone, Default)]
pub struct FakeCaptioner {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    missing: Vec<ModelPart>,
    tell: Option<TellCaptions>,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("missing", &self.missing)
            .field("listening", &self.tell.is_some())
            .finish()
    }
}

impl FakeCaptioner {
    /// One without its model, which is a file of `bytes` bytes.
    #[must_use]
    pub fn without_model(bytes: u64) -> Self {
        let captioner = Self::default();
        captioner.lock().missing = vec![ModelPart {
            name: "model".to_owned(),
            url: "https://models.example/model".to_owned(),
            bytes,
        }];
        captioner
    }

    /// Tell whoever listens, if somebody does.
    pub fn tell(&self, news: CaptionNews) {
        let tell = self.lock().tell.clone();
        if let Some(tell) = tell {
            tell(news);
        }
    }

    #[must_use]
    pub fn is_listening(&self) -> bool {
        self.lock().tell.is_some()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Captioner for FakeCaptioner {
    fn missing(&self) -> Vec<ModelPart> {
        self.lock().missing.clone()
    }

    fn begin(&self, part: &ModelPart) -> Result<Box<dyn PartWriter>, String> {
        Ok(Box::new(FakePart {
            captioner: self.clone(),
            left: part.bytes,
            name: part.name.clone(),
        }))
    }

    fn listen(&self, tell: TellCaptions) {
        self.lock().tell = Some(tell);
    }

    fn stop(&self) {
        self.lock().tell = None;
    }
}

struct FakePart {
    captioner: FakeCaptioner,
    left: u64,
    name: String,
}

impl PartWriter for FakePart {
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.left = self
            .left
            .checked_sub(count)
            .ok_or_else(|| "the file is too long".to_owned())?;
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), String> {
        if self.left > 0 {
            return Err("the file is not whole".to_owned());
        }
        let missing = &mut self.captioner.lock().missing;
        missing.retain(|part| part.name != self.name);
        Ok(())
    }
}
