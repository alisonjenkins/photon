#![recursion_limit = "256"]
//! The headless Photon core (spec 016): implements the `photon-api` contracts.
//!
//! GUIs never depend on this crate; each GUI's binary is the one place that names [`Core`]
//! and hands it to the GUI generically. This is the skeleton: one struct that is a
//! `PhotonCore`, which each migration step fills in.

pub mod client_port;
pub mod links;
pub mod runtime;
pub mod session_meta;
pub mod settings;

use photon_api::Observable;
use photon_api::calls::CallApi;
use photon_api::drafts::DraftsApi;
use photon_api::encryption::EncryptionApi;
use photon_api::keymap::KeymapApi;
use photon_api::rooms::RoomsApi;
use photon_api::sealed::Sealed;
use photon_api::session::SessionApi;
use photon_api::settings::{Edit, SettingsApi, SettingsEditError, SettingsVm};
use photon_api::share::ShareApi;
use photon_api::sounds::SoundsApi;
use photon_api::timeline::TimelineApi;
use settings::SettingsService;

/// Ask the UI for a frame. The `fn()` every `Observable` of the core is built with:
/// `photon-api` cannot name `elementium_platform::ui_wake` itself.
pub fn request_ui_wake() {
    elementium_platform::ui_wake::request();
}

/// The core over a back-end `P` (the client port, in later steps).
#[derive(Debug)]
pub struct Core<P> {
    port: P,
    settings: SettingsService,
}

impl<P> Core<P> {
    #[must_use]
    pub fn new(port: P) -> Self {
        Self {
            port,
            settings: SettingsService::in_memory(request_ui_wake),
        }
    }

    /// The core with `settings` as its settings service, instead of an empty in-memory one.
    #[must_use]
    pub fn with_settings(self, settings: SettingsService) -> Self {
        Self { settings, ..self }
    }

    #[must_use]
    pub const fn port(&self) -> &P {
        &self.port
    }
}

impl<P> Sealed for Core<P> {}
impl<P> SessionApi for Core<P> {}
impl<P> RoomsApi for Core<P> {}
impl<P> TimelineApi for Core<P> {}
impl<P> DraftsApi for Core<P> {}
impl<P> EncryptionApi for Core<P> {}
impl<P> CallApi for Core<P> {}
impl<P> ShareApi for Core<P> {}
impl<P> SettingsApi for Core<P> {
    fn settings(&self) -> &Observable<SettingsVm> {
        self.settings.vm()
    }

    #[tracing::instrument(name = "settings.edit", skip(self, edit))]
    fn edit_setting(&self, page: &str, row: &str, edit: Edit) -> Result<(), SettingsEditError> {
        self.settings.edit(page, row, &edit)
    }
}
impl<P> SoundsApi for Core<P> {}
impl<P> KeymapApi for Core<P> {}

/// The in-memory back-end for tests: it has no network, no disk and no devices.
#[cfg(feature = "fake")]
pub use client_port::FakePort;

/// The real core over fakes. There is no second implementation of the contracts (FR-024).
#[cfg(feature = "fake")]
pub type FakeCore = Core<FakePort>;
