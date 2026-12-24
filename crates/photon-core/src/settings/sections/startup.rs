//! The startup page: whether Photon starts when the user logs in, and whether it has an icon in
//! the tray, from where it goes on with its window closed.
//!
//! What starts at login is the desktop's to say, behind [`StartAtLogin`], and Photon keeps no
//! answer of its own. Each row shows only where a platform offers it.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::settings::{Edit, Page, PageInfo, Row, SettingsEditError};
use photon_platform::start_at_login::StartAtLogin;
use serde::{Deserialize, Serialize};

use crate::settings::{Setting, SettingsService};
use crate::tray::TrayShared;

/// The page's place in the list: after the date and time.
pub const PAGE: PageInfo = PageInfo {
    id: "startup",
    title: "Startup and tray",
    order: 55,
};

/// The row that says whether Photon starts at login.
pub const AT_LOGIN: &str = "at-login";

/// The row that says whether Photon has an icon in the tray.
pub const TRAY: &str = "tray";

/// Whether Photon has an icon in the tray. Off until asked for: closing the window ends Photon
/// without one, and goes on running with one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct TrayPrefs {
    icon: bool,
}

impl Setting for TrayPrefs {
    const KEY: &'static str = "tray";
}

/// What the page asks.
pub struct StartupPage {
    login: Mutex<Option<Arc<dyn StartAtLogin>>>,
    tray: Arc<TrayShared>,
}

impl std::fmt::Debug for StartupPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartupPage").finish_non_exhaustive()
    }
}

impl StartupPage {
    pub(crate) fn new(tray: Arc<TrayShared>) -> Self {
        Self {
            login: Mutex::default(),
            tray,
        }
    }

    /// Show the tray icon if `settings` say so, and its row.
    pub(crate) fn show_tray(&self, settings: &SettingsService) {
        settings.keep::<TrayPrefs>();
        self.tray.switch(tray_wanted(settings));
        self.show(settings);
    }

    /// Ask `desktop` from now on, and show the page in `settings`.
    pub(crate) fn use_desktop(&self, desktop: Arc<dyn StartAtLogin>, settings: &SettingsService) {
        *self.login.lock().unwrap_or_else(PoisonError::into_inner) = Some(desktop);
        self.show(settings);
    }

    /// Show in `settings` what the desktop says now, if there is one to ask.
    pub(crate) fn show(&self, settings: &SettingsService) {
        let mut rows = Vec::new();
        if let Some(desktop) = self.desktop() {
            rows.push(
                Row::toggle(AT_LOGIN, "Start Photon when you log in", desktop.is_on())
                    .hint("Opens its window each time you log in to this computer."),
            );
        }
        if self.tray.is_offered() {
            rows.push(Row::toggle(TRAY, "Tray icon", tray_wanted(settings)).hint(
                "Shows when something is unread. Closing the window then leaves Photon \
                     running, so messages and calls still reach you.",
            ));
        }
        if !rows.is_empty() {
            settings.show(Page { info: PAGE, rows });
        }
    }

    /// Apply `edit` to `row`.
    pub(crate) fn edit(
        &self,
        row: &str,
        edit: &Edit,
        settings: &SettingsService,
    ) -> Result<(), SettingsEditError> {
        let unknown = || SettingsEditError::UnknownRow {
            page: PAGE.id.to_owned(),
            row: row.to_owned(),
        };
        let Edit::Toggle(on) = edit else {
            return Err(unknown());
        };
        match row {
            AT_LOGIN => self.start_at_login(*on, settings).ok_or_else(unknown)?,
            TRAY if self.tray.is_offered() => {
                let kept = settings.set(&TrayPrefs { icon: *on });
                self.tray.switch(*on);
                self.show(settings);
                kept.map(drop).map_err(|error| SettingsEditError::Save {
                    page: PAGE.id.to_owned(),
                    reason: error.to_string(),
                })
            }
            _ => Err(unknown()),
        }
    }

    /// `None` when there is no desktop to ask.
    fn start_at_login(
        &self,
        on: bool,
        settings: &SettingsService,
    ) -> Option<Result<(), SettingsEditError>> {
        let desktop = self.desktop()?;
        let set = desktop.set(on).map_err(|error| {
            tracing::warn!(%error, on, "could not change what starts at login");
            SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason: error.to_string(),
            }
        });
        // Also after a failure: the switch goes back to what is so.
        self.show(settings);
        Some(set)
    }

    fn desktop(&self) -> Option<Arc<dyn StartAtLogin>> {
        self.login
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

fn tray_wanted(settings: &SettingsService) -> bool {
    settings.value::<TrayPrefs>().unwrap_or_default().icon
}
