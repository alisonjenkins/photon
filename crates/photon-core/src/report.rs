//! The report card, served through `ReportApi`.

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::report::ReportState;
use photon_api::report::ReportVm;

use crate::request_ui_wake;

/// The open report card.
#[derive(Debug)]
pub struct ReportShared {
    vm: Observable<Option<ReportVm>>,
    card: Mutex<Option<(RoomId, ReportVm)>>,
}

impl ReportShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            card: Mutex::new(None),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ReportVm>> {
        &self.vm
    }

    fn card(&self) -> MutexGuard<'_, Option<(RoomId, ReportVm)>> {
        self.card.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open `card`, about a message of `room`.
    pub fn open(&self, room: RoomId, card: ReportVm) {
        *self.card() = Some((room, card.clone()));
        self.vm.publish(Some(card));
    }

    /// Start sending the report, unless it is there or on its way: the message it is about.
    pub fn begin(&self) -> Option<(RoomId, EventId)> {
        let mut open = self.card();
        let (room, card) = open
            .as_mut()
            .filter(|(_, card)| matches!(card.state, ReportState::NotAsked | ReportState::Failed))?;
        card.state = ReportState::Sending;
        let (about, shown) = ((room.clone(), card.event.clone()), card.clone());
        drop(open);
        self.vm.publish(Some(shown));
        Some(about)
    }

    /// The report on `event` ended. Nothing to show when the card was closed, or opened on
    /// another message, since.
    pub fn ended(&self, event: &EventId, sent: bool) {
        let mut open = self.card();
        let Some((_, card)) = open.as_mut().filter(|(_, card)| card.event == *event) else {
            return;
        };
        card.state = if sent {
            ReportState::Sent
        } else {
            ReportState::Failed
        };
        let shown = card.clone();
        drop(open);
        self.vm.publish(Some(shown));
    }

    pub fn close(&self) {
        if self.card().take().is_some() {
            self.vm.publish(None);
        }
    }
}
