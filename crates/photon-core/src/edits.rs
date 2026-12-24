//! The card with a message's versions, served through `EditsApi`.

use photon_api::EventId;
use photon_api::Observable;
use photon_api::edits::EditsState;
use photon_api::edits::EditsVm;

use crate::request_ui_wake;

/// The open card.
#[derive(Debug)]
pub struct EditsShared {
    vm: Observable<Option<EditsVm>>,
}

impl EditsShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<EditsVm>> {
        &self.vm
    }

    /// Show `state` for `event`.
    pub fn show(&self, event: EventId, state: EditsState) {
        self.vm.publish(Some(EditsVm { event, state }));
    }

    /// `event` was read: nothing to show when the card was closed, or opened on another message,
    /// since.
    pub fn read(&self, event: EventId, state: EditsState) {
        let waits = self
            .vm
            .snapshot()
            .as_ref()
            .as_ref()
            .is_some_and(|card| card.event == event && card.state == EditsState::Loading);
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
