//! The running call's recording, served through `RecordingApi` (spec 021 B8).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::calls::{CallStatus, CallVm};
use photon_api::recording::{Recording, RecordingFailure, RecordingVm};
use photon_api::{Observable, RoomId};
use photon_platform::recording::{CallRecorder, RecordingSource};

use crate::request_ui_wake;
use crate::settings::sections::calls::holds_call;
use crate::voice::VoiceControl;

pub struct RecordingShared {
    vm: Observable<RecordingVm>,
    state: Mutex<State>,
    /// Holds the tape the call's sound goes on.
    voice: Arc<VoiceControl>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend, where the platform can record.
    recorder: Option<Arc<dyn CallRecorder>>,
    /// The room of the call this device is in.
    in_call: Option<RoomId>,
    /// Counts the recordings, so that a late word on an old one is not taken for the new.
    run: u64,
}

impl std::fmt::Debug for RecordingShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl RecordingShared {
    pub fn new(voice: Arc<VoiceControl>) -> Self {
        Self {
            vm: Observable::new(RecordingVm::default(), request_ui_wake),
            state: Mutex::default(),
            voice,
        }
    }

    pub const fn vm(&self) -> &Observable<RecordingVm> {
        &self.vm
    }

    pub fn use_recorder(&self, recorder: Arc<dyn CallRecorder>) {
        self.lock().recorder = Some(recorder);
        self.vm.publish(RecordingVm {
            offered: true,
            ..RecordingVm::clone(&self.vm.snapshot())
        });
    }

    /// The call changed. A recording ends with its call.
    pub fn call(&self, call: &CallVm) {
        // A call that failed waits to be left, perhaps all night.
        let up = holds_call(call) && !matches!(call.status, CallStatus::Failed(_));
        let room = call.room.clone().filter(|_| up);
        let mut state = self.lock();
        if state.in_call == room {
            return;
        }
        state.in_call = room;
        let recorder = state.recorder.clone();
        match self.vm.snapshot().recording {
            Recording::On => self.finish(recorder.as_deref()),
            // Recording has not begun, and `begin` finds the call gone.
            Recording::Starting => self.show(Recording::Off),
            Recording::Off | Recording::Saved { .. } | Recording::Failed(_) => {}
        }
        drop(state);
    }

    /// The room is about to be told; `false` when a recording runs or none can.
    pub fn prepare(&self) -> bool {
        let state = self.lock();
        let running = matches!(
            self.vm.snapshot().recording,
            Recording::Starting | Recording::On
        );
        let ready = state.recorder.is_some() && !running;
        if ready {
            self.show(Recording::Starting);
        }
        drop(state);
        ready
    }

    /// The room was told: record the call of `room` to a file called something like `name`.
    pub fn begin(self: &Arc<Self>, room: &RoomId, name: &str) {
        let mut state = self.lock();
        let Some(recorder) = state.recorder.clone() else {
            return;
        };
        let waits = self.vm.snapshot().recording == Recording::Starting;
        if !waits || state.in_call.as_ref() != Some(room) {
            tracing::info!("the call ended before its recording began");
            return;
        }
        state.run = state.run.wrapping_add(1);
        let run = state.run;
        let shared = Arc::downgrade(self);
        let ended = Box::new(move |reason: String| {
            if let Some(shared) = shared.upgrade() {
                shared.ended(run, &reason);
            }
        });
        self.voice.tape().want(true);
        let tape: Arc<dyn RecordingSource> =
            Arc::<crate::voice::CallTape>::clone(self.voice.tape());
        match recorder.start(name, tape, ended) {
            Ok(()) => {
                tracing::info!("recording the call");
                self.show(Recording::On);
            }
            Err(reason) => {
                self.voice.tape().want(false);
                self.show(file_failure(&reason));
            }
        }
        drop(state);
    }

    /// The room could not be told.
    pub fn not_told(&self) {
        let state = self.lock();
        if self.vm.snapshot().recording == Recording::Starting {
            self.show(Recording::Failed(RecordingFailure::RoomNotTold));
        }
        drop(state);
    }

    /// Finish the file; `false` when nothing was being recorded.
    pub fn stop(&self) -> bool {
        let state = self.lock();
        let on = self.vm.snapshot().recording == Recording::On;
        if on {
            self.finish(state.recorder.as_deref());
        }
        drop(state);
        on
    }

    /// Put away what the last recording came to.
    pub fn forget(&self) {
        let state = self.lock();
        if self.vm.snapshot().outcome().is_some() {
            self.show(Recording::Off);
        }
        drop(state);
    }

    /// The recorder gave up on recording number `run`.
    fn ended(&self, run: u64, reason: &str) {
        let state = self.lock();
        if state.run == run && self.vm.snapshot().recording == Recording::On {
            self.voice.tape().want(false);
            self.show(file_failure(reason));
        }
        drop(state);
    }

    fn finish(&self, recorder: Option<&dyn CallRecorder>) {
        let Some(recorder) = recorder else {
            return;
        };
        let file = recorder.stop();
        self.voice.tape().want(false);
        self.show(match file {
            Ok(file) => {
                tracing::info!("the recording is saved");
                Recording::Saved {
                    file: Arc::from(file),
                }
            }
            Err(reason) => file_failure(&reason),
        });
    }

    fn show(&self, recording: Recording) {
        let offered = self.vm.snapshot().offered;
        self.vm.publish(RecordingVm { offered, recording });
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn file_failure(reason: &str) -> Recording {
    tracing::warn!(reason, "the recording failed");
    Recording::Failed(RecordingFailure::File {
        reason: Arc::from(reason),
    })
}

/// What the recording that starts at `now` is called.
pub fn file_name(now: &jiff::ZonedDateTime) -> String {
    format!("Call {}.ogg", now.strftime("%Y-%m-%d %H.%M"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_for_when_it_starts() {
        let now: jiff::ZonedDateTime = "2026-12-24T14:05:09[UTC]".parse().unwrap();
        assert_eq!(file_name(&now), "Call 2026-12-24 14.05.ogg");
    }
}
