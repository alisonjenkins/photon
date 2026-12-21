//! Saving diagnostics, from the settings' telemetry page or its shortcut.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::diagnostics::Diagnostics;

impl<C: PhotonCore> Shell<C> {
    /// Save diagnostics through `diagnostics`: the lines this run keeps, to the platform's
    /// folder.
    #[must_use]
    pub fn with_diagnostics(mut self, diagnostics: Diagnostics) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    /// Write the diagnostics file now, and say where it went or why it did not.
    pub(super) fn save_diagnostics(&mut self) -> Task<Message> {
        tracing::info!("saving diagnostics");
        // The saved file then says where the memory was.
        photon_native::memory::log_breakdown("saving diagnostics");
        self.file_notice = Some(self.diagnostics.save());
        Task::none()
    }
}
