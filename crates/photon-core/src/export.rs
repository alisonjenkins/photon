//! The export card, served through `ExportApi`.
//!
//! Opening and closing stop the export that runs. They bump a generation too, so one that had
//! already begun to write cannot change the card that came after.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_util::future::AbortHandle;
use futures_util::future::AbortRegistration;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::export::ExportFormat;
use photon_api::export::ExportRange;
use photon_api::export::ExportState;
use photon_api::export::ExportVm;

use crate::request_ui_wake;

/// The open card.
#[derive(Debug)]
pub struct ExportShared {
    vm: Observable<Option<ExportVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    card: Option<ExportVm>,
    running: Option<AbortHandle>,
}

impl ExportShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ExportVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Show `card` in place of any other, which stops its export.
    fn show(&self, card: Option<ExportVm>) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        state.card.clone_from(&card);
        if let Some(running) = state.running.take() {
            running.abort();
        }
        drop(state);
        self.vm.publish(card);
    }

    pub fn open(&self, room: &RoomId, name: Arc<str>) {
        self.show(Some(ExportVm {
            room: room.clone(),
            name,
            range: ExportRange::default(),
            format: ExportFormat::default(),
            state: ExportState::Choosing,
        }));
    }

    pub fn close(&self) {
        if self.vm.snapshot().is_some() {
            self.show(None);
        }
    }

    pub fn choose(&self, range: ExportRange, format: ExportFormat) {
        let mut state = self.state();
        let Some(card) = &mut state.card else {
            return;
        };
        if matches!(card.state, ExportState::Reading(_)) {
            return;
        }
        card.range = range;
        card.format = format;
        card.state = ExportState::Choosing;
        let shown = card.clone();
        drop(state);
        self.vm.publish(Some(shown));
    }

    /// Start the open card's export: its generation, what was chosen, and what stops it.
    /// `None` while one runs.
    pub fn start(&self) -> Option<(u64, ExportVm, AbortRegistration)> {
        let mut state = self.state();
        let generation = state.generation.wrapping_add(1);
        let card = state.card.as_mut()?;
        if matches!(card.state, ExportState::Reading(_)) {
            return None;
        }
        card.state = ExportState::Reading(0);
        let shown = card.clone();
        state.generation = generation;
        let (handle, stop) = AbortHandle::new_pair();
        state.running = Some(handle);
        drop(state);
        self.vm.publish(Some(shown.clone()));
        Some((generation, shown, stop))
    }

    /// Say how the export of `generation` goes, unless it was stopped.
    pub fn goes(&self, generation: u64, now: ExportState) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(card) = &mut state.card else {
            return;
        };
        card.state = now;
        let shown = card.clone();
        drop(state);
        self.vm.publish(Some(shown));
    }
}
