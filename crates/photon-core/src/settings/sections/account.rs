//! The account page: who is signed in, the recovery key, and signing out.
//!
//! The core builds it from the session and encryption state it already holds. Its buttons ask
//! the frontend to open its own recovery panel and sign-out card, which take over from the
//! settings screen.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::encryption::{EncryptionStatus, RecoveryStatus};
use photon_api::events::Surface;
use photon_api::server_page::ServerPage;
use photon_api::session::UserSummary;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::streamer::HIDDEN;
use photon_text::tr;

use crate::settings::SettingsService;

/// The page's place in the list: first.
pub const PAGE: PageInfo = PageInfo {
    id: "account",
    title: "Account",
    group: PageGroup::Account,
    order: 10,
};

/// The button that opens the recovery panel.
pub const OPEN_RECOVERY: &str = "open-recovery";
/// The button that opens the list of sessions.
pub const OPEN_SESSIONS: &str = "open-sessions";
/// The button that opens the homeserver's page for the password and email.
pub const OPEN_SERVER_PAGE: &str = "open-server-page";
/// The button that opens the homeserver's page for closing the account.
pub const OPEN_CLOSE_ACCOUNT: &str = "open-close-account";
/// The button that opens the card that signs another device in.
pub const LINK_DEVICE: &str = "link-device";
/// The button that opens the card of the accounts on this device.
pub const OPEN_ACCOUNTS: &str = "open-accounts";
/// The button that opens the sign-out card.
pub const SIGN_OUT: &str = "sign-out";

/// The surface a button of this page opens; `None` for an id that is not one of its buttons.
#[must_use]
pub fn surface_of(action: &str) -> Option<Surface> {
    match action {
        OPEN_RECOVERY => Some(Surface::Recovery),
        OPEN_SESSIONS => Some(Surface::Sessions),
        LINK_DEVICE => Some(Surface::LinkDevice),
        OPEN_ACCOUNTS => Some(Surface::Accounts),
        SIGN_OUT => Some(Surface::SignOut),
        _ => None,
    }
}

/// The page of the homeserver a button of this page opens; `None` for any other id.
#[must_use]
pub fn server_page_of(action: &str) -> Option<ServerPage> {
    match action {
        OPEN_SERVER_PAGE => Some(ServerPage::Details),
        OPEN_CLOSE_ACCOUNT => Some(ServerPage::CloseAccount),
        _ => None,
    }
}

/// The rows for the signed-in `user`, if any, and the last encryption `status` read. The
/// address is left out while `hidden`.
#[must_use]
pub fn rows(user: Option<&UserSummary>, status: Option<&EncryptionStatus>, hidden: bool) -> Vec<Row> {
    let user = user.map_or_default(|user| {
        if hidden {
            tr(HIDDEN).to_owned()
        } else {
            user.user_id.to_string()
        }
    });
    let recovery = match status.map(|status| status.recovery) {
        Some(RecoveryStatus::Enabled) => tr!("Set up"),
        Some(RecoveryStatus::Incomplete) => tr!("Incomplete"),
        Some(RecoveryStatus::Unknown | RecoveryStatus::Disabled) => tr!("Not set up"),
        None => tr!("Checking…"),
    };
    vec![
        Row::value("user", "Signed in as", user),
        Row::value("recovery", "Recovery key", recovery)
            .hint("Keeps your encrypted history if this device is lost. Ctrl+Alt+Shift+R.")
            .action(OPEN_RECOVERY, "Manage…"),
        Row::note("sessions", "Your sessions")
            .hint("Everywhere you are signed in: rename, verify or sign them out.")
            .action(OPEN_SESSIONS, "Manage…"),
        Row::note("server-page", "Password and email")
            .hint("Changed on your server's own page, in your browser.")
            .action(OPEN_SERVER_PAGE, "Open page"),
        Row::note("link-device", "Link another device")
            .hint("Sign in on a phone or computer by scanning a QR code with it.")
            .action(LINK_DEVICE, "Show code…"),
        Row::note("sign-out", "Sign out of this device")
            .hint("Leaves any call first. Ctrl+Alt+Shift+O.")
            .action(SIGN_OUT, "Sign out…"),
        Row::note("close-account", "Close your account")
            .hint("For good, on your server's own page, which asks before it does.")
            .action(OPEN_CLOSE_ACCOUNT, "Open page"),
    ]
}

fn accounts_row() -> Row {
    Row::note("accounts", "Other accounts")
        .hint("Stay signed in to more than one, and switch between them.")
        .action(OPEN_ACCOUNTS, "Switch or add…")
}

/// What the page was last built from.
#[derive(Debug, Default)]
struct Seen {
    user: Option<UserSummary>,
    status: Option<EncryptionStatus>,
    /// Streamer mode hides who the user is.
    hidden: bool,
    /// More than one account can be signed in on this device.
    accounts: bool,
}

/// Keeps the account page in step with the session and encryption state. The session and
/// encryption services tell it each change as they publish their own view models.
#[derive(Debug)]
pub struct AccountPage {
    settings: Mutex<Arc<SettingsService>>,
    seen: Mutex<Seen>,
}

impl AccountPage {
    /// The page, shown at once in `settings` as signed out and not yet checked.
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        let page = Self {
            settings: Mutex::new(settings),
            seen: Mutex::new(Seen::default()),
        };
        page.change(|_| {});
        page
    }

    /// Show the page in `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        self.change(|_| {});
    }

    /// The signed-in user changed.
    pub fn user(&self, user: Option<&UserSummary>) {
        self.change(|seen| seen.user = user.cloned());
    }

    /// Streamer mode hides who the user is, or shows it again.
    pub fn hide(&self, hidden: bool) {
        self.change(|seen| seen.hidden = hidden);
    }

    /// Whether more than one account can be signed in on this device.
    pub fn accounts(&self, several: bool) {
        self.change(|seen| seen.accounts = several);
    }

    /// The encryption status changed.
    pub fn encryption(&self, status: Option<&EncryptionStatus>) {
        self.change(|seen| seen.status = status.cloned());
    }

    // The lock on `seen` is held while the page is shown, so two changes racing cannot
    // leave the older one on screen.
    fn change(&self, change: impl FnOnce(&mut Seen)) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut seen);
        let mut rows = rows(seen.user.as_ref(), seen.status.as_ref(), seen.hidden);
        if seen.accounts {
            // Below who is signed in.
            rows.insert(1.min(rows.len()), accounts_row());
        }
        let page = Page { info: PAGE, rows };
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        settings.show(page);
        drop(seen);
    }
}
