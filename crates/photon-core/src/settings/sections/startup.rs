//! The desktop page: whether Photon starts when the user logs in, whether `matrix:` links open
//! in it, and whether it has an icon in the tray, from where it goes on with its window closed.
//!
//! What starts at login and where links open is the desktop's to say, behind [`StartAtLogin`]
//! and [`MatrixLinks`], and Photon keeps no answer of its own. Each row shows only where a platform offers it.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_platform::matrix_links::MatrixLinks;
use photon_platform::start_at_login::StartAtLogin;
use serde::{Deserialize, Serialize};

use crate::settings::{Setting, SettingsService};
use crate::tray::TrayShared;

/// The page's place in the list: after the date and time.
pub const PAGE: PageInfo = PageInfo {
    id: "startup",
    title: "Desktop",
    group: PageGroup::Computer,
    order: 55,
};

/// The row that says whether Photon starts at login.
pub const AT_LOGIN: &str = "at-login";

/// The row that says whether `matrix:` links open in Photon.
pub const LINKS: &str = "matrix-links";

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
    links: Mutex<Option<Arc<dyn MatrixLinks>>>,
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
            links: Mutex::default(),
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

    /// Ask `desktop` about links from now on, and show its row.
    pub(crate) fn use_matrix_links(
        &self,
        desktop: Arc<dyn MatrixLinks>,
        settings: &SettingsService,
    ) {
        *self.links.lock().unwrap_or_else(PoisonError::into_inner) = Some(desktop);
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
        if let Some(links) = self.links() {
            rows.push(
                Row::toggle(LINKS, "Open Matrix links in Photon", links.is_on())
                    .hint("For links that start with matrix: in other apps, such as a browser."),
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
            AT_LOGIN => {
                let desktop = self.desktop().ok_or_else(unknown)?;
                self.changed(row, desktop.set(*on), settings)
            }
            LINKS => {
                let links = self.links().ok_or_else(unknown)?;
                self.changed(row, links.set(*on), settings)
            }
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

    /// The desktop's answer to a change of `row`.
    fn changed(
        &self,
        row: &str,
        set: std::io::Result<()>,
        settings: &SettingsService,
    ) -> Result<(), SettingsEditError> {
        let set = set.map_err(|error| {
            tracing::warn!(%error, row, "the desktop's choice could not be changed");
            SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason: error.to_string(),
            }
        });
        // Also after a failure: the switch goes back to what is so.
        self.show(settings);
        set
    }

    fn links(&self) -> Option<Arc<dyn MatrixLinks>> {
        self.links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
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
