//! Calls over no homeserver and no media: the fake records what the core asked and joins
//! or fails as a test scripts, so no call touches a network or a sound device.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use std::sync::PoisonError;

use super::FakePort;
use crate::client_port::{CallPortError, CallsPort};

/// What the core asked of the fake call, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeCallCommand {
    Join { room_id: String },
    Leave,
    Microphone { muted: bool },
    Camera { on: bool },
    Volume { user_id: String, percent: u8 },
}

/// The scripted call: the failure the next join gets, and the commands received.
#[derive(Debug, Default)]
pub struct FakeCalls {
    fail_next_join: Option<CallPortError>,
    commands: Vec<FakeCallCommand>,
}

impl FakePort {
    /// Make the next join fail with `error`.
    pub fn fail_next_call_join(&self, error: CallPortError) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fail_next_join = Some(error);
    }

    /// Every call command the core sent, oldest first.
    #[must_use]
    pub fn call_commands(&self) -> Vec<FakeCallCommand> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .commands
            .clone()
    }

    fn record(&self, command: FakeCallCommand) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .commands
            .push(command);
    }
}

impl CallsPort for FakePort {
    fn join_call(
        &self,
        room_id: &str,
    ) -> elementium_platform::BoxFuture<'static, Result<(), CallPortError>> {
        self.record(FakeCallCommand::Join {
            room_id: room_id.to_owned(),
        });
        let failure = self
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fail_next_join
            .take();
        Box::pin(async move { failure.map_or(Ok(()), Err) })
    }

    fn leave_call(&self) -> elementium_platform::BoxFuture<'static, ()> {
        self.record(FakeCallCommand::Leave);
        Box::pin(async {})
    }

    fn set_call_microphone_muted(&self, muted: bool) {
        self.record(FakeCallCommand::Microphone { muted });
    }

    fn set_call_camera_on(&self, on: bool) {
        self.record(FakeCallCommand::Camera { on });
    }

    fn set_call_participant_volume(&self, user_id: &str, percent: u8) {
        self.record(FakeCallCommand::Volume {
            user_id: user_id.to_owned(),
            percent,
        });
    }
}
