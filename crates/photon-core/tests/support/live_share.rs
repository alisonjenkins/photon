//! A share of a whole monitor that a core test starts and stops, and what was done with that
//! monitor's mouse and keyboard.

#![allow(dead_code, reason = "each test uses what it needs")]

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use photon_core::call::controls::{ControlsStatus, ShareChange, ShareControl, ShareState};
use photon_core::call::session::{CallSession, MembershipPort};
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_platform::call_media::CallMediaBackend;
use photon_platform::devices::CameraBackend;
use photon_platform::{AudioScope, HeldInput, MaybeSend, ScreenInput};
use photon_types::MediaDevice;
use photon_types::screen_act::ScreenAct;

thread_local! {
    /// The call runs on the test's own thread.
    static DONE: RefCell<Vec<ScreenAct>> = const { RefCell::new(Vec::new()) };
}

/// What was done with the monitor's mouse and keyboard since they were last taken hold of.
pub fn desktop_did() -> Vec<ScreenAct> {
    DONE.with_borrow(Clone::clone)
}

struct Desktop;

impl ScreenInput for Desktop {
    fn take(&self) -> Box<dyn HeldInput> {
        DONE.with_borrow_mut(Vec::clear);
        Box::new(Self)
    }
}

impl HeldInput for Desktop {
    fn act(&mut self, acts: &[ScreenAct]) {
        DONE.with_borrow_mut(|done| done.extend(acts));
    }

    fn works(&self) -> bool {
        true
    }
}

/// A screen share that is live from its start to its stop.
#[derive(Debug, Default)]
pub struct LiveShare(bool);

#[derive(Debug, thiserror::Error)]
#[error("not in these tests")]
pub struct NotHere;

impl ShareState for LiveShare {
    type Error = NotHere;

    fn fill_status(&self, status: &mut ControlsStatus) {
        status.screen_live = self.0;
    }

    fn set_error(&mut self, _error: Option<String>) {}

    fn set_follow_active_tab(&mut self, _on: bool) {}

    async fn list_sounds(&mut self) {}

    async fn follow_audio(&mut self, _now: Duration) -> bool {
        false
    }

    fn input(&self) -> Option<Arc<dyn ScreenInput>> {
        self.0.then(|| {
            let input: Arc<dyn ScreenInput> = Arc::new(Desktop);
            input
        })
    }
}

impl<M, G, S> ShareControl<M, G, S> for LiveShare
where
    M: CallMediaBackend,
    G: SfuGrantProvider + MaybeSend,
    S: MembershipPort + MaybeSend,
{
    async fn end_if_not_restored(&mut self, _session: &mut CallSession<M, G, S>) -> ShareChange {
        ShareChange::Unchanged
    }

    async fn end_if_gone(&mut self, _session: &mut CallSession<M, G, S>) -> ShareChange {
        ShareChange::Unchanged
    }

    async fn start_screen(&mut self, _session: &mut CallSession<M, G, S>) -> Result<(), NotHere> {
        self.0 = true;
        Ok(())
    }

    async fn start_camera<C: CameraBackend>(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _cameras: &C,
        _device: &MediaDevice,
    ) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn start_sound(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn start_stream(&mut self) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn start_stream_if_ready(&mut self, _session: &mut CallSession<M, G, S>) -> bool {
        false
    }

    async fn set_audio(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> Result<(), NotHere> {
        Err(NotHere)
    }

    async fn stop(&mut self, _session: &mut CallSession<M, G, S>) {
        self.0 = false;
    }

    async fn leave(&mut self, _session: &mut CallSession<M, G, S>) {
        self.0 = false;
    }
}
