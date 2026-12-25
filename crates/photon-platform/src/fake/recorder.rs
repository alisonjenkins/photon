//! A recorder that keeps no file: what it was asked, and the samples it took.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::recording::{CallRecorder, RecordingEnded, RecordingSource};

/// A [`CallRecorder`] for tests. It takes samples only when told to.
#[derive(Default)]
pub struct FakeRecorder {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The name asked for, what to record and whom to tell, while one runs.
    running: Option<(String, Arc<dyn RecordingSource>, RecordingEnded)>,
    /// Why the next start or stop fails.
    refusal: Option<String>,
    started: u32,
}

impl std::fmt::Debug for FakeRecorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeRecorder").finish_non_exhaustive()
    }
}

impl FakeRecorder {
    /// Fail the next start or stop with `reason`.
    pub fn refuse(&self, reason: &str) {
        self.lock().refusal = Some(reason.to_owned());
    }

    /// End the running recording by itself, as a full disk does.
    pub fn give_up(&self, reason: &str) {
        let running = self.lock().running.take();
        if let Some((_, _, ended)) = running {
            ended(reason.to_owned());
        }
    }

    /// Take `frames` stereo frames of what is recorded; `None` when nothing is.
    #[must_use]
    pub fn take(&self, frames: usize) -> Option<Vec<f32>> {
        let source = self
            .lock()
            .running
            .as_ref()
            .map(|(_, source, _)| Arc::clone(source))?;
        let mut stereo = vec![0.0; frames.saturating_mul(2)];
        source.next(&mut stereo);
        Some(stereo)
    }

    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.lock().running.is_some()
    }

    /// How many recordings were started.
    #[must_use]
    pub fn started(&self) -> u32 {
        self.lock().started
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl CallRecorder for FakeRecorder {
    fn start(
        &self,
        name: &str,
        source: Arc<dyn RecordingSource>,
        ended: RecordingEnded,
    ) -> Result<(), String> {
        let mut state = self.lock();
        if let Some(reason) = state.refusal.take() {
            return Err(reason);
        }
        state.running = Some((name.to_owned(), source, ended));
        state.started = state.started.saturating_add(1);
        drop(state);
        Ok(())
    }

    fn stop(&self) -> Result<String, String> {
        let mut state = self.lock();
        let running = state.running.take();
        let refusal = state.refusal.take();
        drop(state);
        match (refusal, running) {
            (Some(reason), _) => Err(reason),
            (None, Some((name, ..))) => Ok(name),
            (None, None) => Err("nothing was being recorded".to_owned()),
        }
    }
}
