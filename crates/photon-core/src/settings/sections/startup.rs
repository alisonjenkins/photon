//! The startup page: whether Photon starts when the user logs in.
//!
//! The answer is the desktop's, behind [`StartAtLogin`], and Photon keeps none of its own. The
//! page shows only where a platform gives one.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::settings::{Edit, Page, PageInfo, Row, SettingsEditError};
use photon_platform::start_at_login::StartAtLogin;

use crate::settings::SettingsService;

/// The page's place in the list: after the date and time.
pub const PAGE: PageInfo = PageInfo {
    id: "startup",
    title: "Startup",
    order: 55,
};

/// The row that says whether Photon starts at login.
pub const AT_LOGIN: &str = "at-login";

/// What the page asks.
#[derive(Default)]
pub struct StartupPage(Mutex<Option<Arc<dyn StartAtLogin>>>);

impl std::fmt::Debug for StartupPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartupPage").finish_non_exhaustive()
    }
}

impl StartupPage {
    /// Ask `desktop` from now on, and show the page in `settings`.
    pub(crate) fn use_desktop(&self, desktop: Arc<dyn StartAtLogin>, settings: &SettingsService) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(desktop);
        self.show(settings);
    }

    /// Show in `settings` what the desktop says now, if there is one to ask.
    pub(crate) fn show(&self, settings: &SettingsService) {
        let Some(desktop) = self.desktop() else {
            return;
        };
        let row = Row::toggle(AT_LOGIN, "Start Photon when you log in", desktop.is_on())
            .hint("Opens its window each time you log in to this computer.");
        settings.show(Page {
            info: PAGE,
            rows: vec![row],
        });
    }

    /// Apply `edit` to `row`.
    pub(crate) fn edit(
        &self,
        row: &str,
        edit: &Edit,
        settings: &SettingsService,
    ) -> Result<(), SettingsEditError> {
        let desktop = self
            .desktop()
            .ok_or_else(|| SettingsEditError::UnknownPage {
                page: PAGE.id.to_owned(),
            })?;
        let (AT_LOGIN, Edit::Toggle(on)) = (row, edit) else {
            return Err(SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: row.to_owned(),
            });
        };
        let set = desktop.set(*on).map_err(|error| {
            tracing::warn!(%error, on, "could not change what starts at login");
            SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason: error.to_string(),
            }
        });
        // Also after a failure: the switch goes back to what is so.
        self.show(settings);
        set
    }

    fn desktop(&self) -> Option<Arc<dyn StartAtLogin>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
