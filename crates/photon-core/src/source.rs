//! The card with a message's source, served through `SourceApi`.

use photon_api::EventId;
use photon_api::Observable;
use photon_api::source::SourceState;
use photon_api::source::SourceVm;

use crate::request_ui_wake;

/// The open card.
#[derive(Debug)]
pub struct SourceShared {
    vm: Observable<Option<SourceVm>>,
}

impl SourceShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<SourceVm>> {
        &self.vm
    }

    /// Show `state` for `event`.
    pub fn show(&self, event: EventId, state: SourceState) {
        self.vm.publish(Some(SourceVm { event, state }));
    }

    /// `event` was read: nothing to show when the card was closed, or opened on another message,
    /// since.
    pub fn read(&self, event: EventId, state: SourceState) {
        let waits = self
            .vm
            .snapshot()
            .as_ref()
            .as_ref()
            .is_some_and(|card| card.event == event && card.state == SourceState::Loading);
        if waits {
            self.show(event, state);
        }
    }

    pub fn close(&self) {
        if self.vm.snapshot().is_some() {
            self.vm.publish(None);
        }
    }
}
