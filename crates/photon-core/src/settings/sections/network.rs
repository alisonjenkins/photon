//! The network page: whether the homeserver is reached directly or through a proxy.
//!
//! The choice is [`ProxyPrefs`], read from its file each time a client is built. The proxy's
//! password goes to the secret store and is never on the page or in the file.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_client::ProxyAddress;
use photon_platform::SecretStore;

use crate::authorities::AuthoritySettings;
use crate::proxy::ProxyError;
use crate::proxy::ProxyMode;
use crate::proxy::ProxyPrefs;
use crate::proxy::ProxySettings;
use crate::proxy::keep_password;
use crate::runtime::Spawner;
use crate::settings::SettingsError;
use crate::settings::SettingsService;
use crate::settings::sections::authorities;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "network",
    title: "Network",
    order: 58,
};

const MODE: &str = "mode";
const ADDRESS: &str = "address";
const PASSWORD: &str = "password";
const FORGET: &str = "forget";

/// The choices in the order they are offered.
const MODES: [(ProxyMode, &str); 3] = [
    (ProxyMode::System, "System settings"),
    (ProxyMode::Direct, "No proxy"),
    (ProxyMode::Proxy, "Proxy address"),
];

/// What the page needs from the frontend, once it has handed it in.
#[derive(Clone)]
struct Place {
    settings: ProxySettings,
    secrets: Arc<dyn SecretStore>,
    spawner: Spawner,
}

/// What the secret store still has to be told.
enum Password {
    Keep(ProxyAddress),
    Forget,
}

/// How the kept choice stands.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// The secret store is being asked.
    Checking,
    Ready,
    /// The choice works, but the password it no longer uses could not be removed.
    NotForgotten(String),
    /// Why nothing can connect.
    Unusable(String),
}

/// The page's rows for the choice as read from its file.
fn rows(
    prefs: &Result<ProxyPrefs, SettingsError>,
    authorities: &AuthoritySettings,
    state: &State,
) -> Vec<Row> {
    let selected = prefs
        .as_ref()
        .ok()
        .and_then(|prefs| MODES.iter().position(|(mode, _)| *mode == prefs.mode));
    let mut rows = vec![
        Row::choice(
            MODE,
            "Connect to your homeserver with",
            MODES.map(|(_, label)| label),
            selected.unwrap_or(MODES.len()),
        )
        .hint(
            "System settings are the ALL_PROXY, HTTPS_PROXY, HTTP_PROXY and NO_PROXY variables \
             Photon was started with.",
        ),
    ];
    if let Ok(prefs) = prefs
        && prefs.mode == ProxyMode::Proxy
    {
        rows.push(
            Row::text(
                ADDRESS,
                "Proxy address",
                prefs
                    .parsed()
                    .map_or_else(|_| String::new(), |address| address.to_string()),
                "socks5h://127.0.0.1:9050",
            )
            .hint(
                "Starts with http://, https://, socks5:// or socks5h://. For Tor, use \
                 socks5h://127.0.0.1:9050. With socks5h the proxy looks up server names; with \
                 socks5 this computer does, and your network can see the lookups. A login goes \
                 in front of the host: http://name:password@host:port.",
            ),
        );
        if prefs.has_password {
            rows.push(
                Row::value(PASSWORD, "Proxy password", "saved in your keyring")
                    .hint("Entering another address forgets it.")
                    .action(FORGET, "Forget"),
            );
        }
    }
    match state {
        State::Checking => {
            rows.push(Row::note("state", "Saving…").hint("Asking your keyring."));
        }
        State::Ready => {}
        State::NotForgotten(problem) => rows.push(
            Row::note("state", "The old password is still saved")
                .hint(format!("Because {problem}.")),
        ),
        State::Unusable(problem) => rows.push(Row::note("state", "Photon cannot connect").hint(
            format!("Because {problem}. It will not connect directly instead."),
        )),
    }
    rows.extend(authorities::rows(authorities));
    rows.push(Row::note("when", "When it applies").hint(
        "To your next sign-in. If you are signed in already, restart Photon to use a change.",
    ));
    rows.push(Row::note("calls", "Calls do not use the proxy").hint(
        "Sound, video and call set-up go straight to the call's media server, which sees your \
         IP address.",
    ));
    rows.push(
        Row::note("browser", "Single sign-on")
            .hint(
                "The sign-in page opens in your web browser, which uses its own proxy settings and \
                 trusts its own certificate authorities.",
            ),
    );
    rows
}

/// The state on screen.
struct Shown {
    /// Counts the changes, so only the newest one's outcome is shown.
    change: u64,
    state: State,
}

/// Keeps the network page and the kept choice in step.
pub struct NetworkPage {
    settings: Mutex<Arc<SettingsService>>,
    place: Mutex<Option<Place>>,
    /// Its lock is held while the page is shown, so two changes racing cannot leave the older
    /// one on screen.
    shown: Mutex<Shown>,
    /// The newest password change not yet handed to the secret store.
    password: Mutex<Option<Password>>,
    /// Held over each secret store change, so an older one cannot land after a newer one.
    storing: futures_util::lock::Mutex<()>,
}

impl std::fmt::Debug for NetworkPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetworkPage").finish_non_exhaustive()
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl NetworkPage {
    /// The page, not shown until [`Self::start`]: a frontend that cannot choose has none.
    #[must_use]
    pub const fn new(settings: Arc<SettingsService>) -> Self {
        Self {
            settings: Mutex::new(settings),
            place: Mutex::new(None),
            shown: Mutex::new(Shown {
                change: 0,
                state: State::Ready,
            }),
            password: Mutex::new(None),
            storing: futures_util::lock::Mutex::new(()),
        }
    }

    /// Show the page in `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        *lock(&self.settings) = settings;
        self.show(&lock(&self.shown).state);
    }

    /// Show the page over the choice in `settings`, the same the client port reads, keeping
    /// the password in `secrets`.
    pub fn start(
        self: &Arc<Self>,
        settings: ProxySettings,
        secrets: Arc<dyn SecretStore>,
        spawner: Spawner,
    ) {
        *lock(&self.place) = Some(Place {
            settings,
            secrets,
            spawner,
        });
        self.settle();
    }

    /// Applies `edit` to `row`.
    ///
    /// # Errors
    /// [`SettingsEditError::Refused`] for an address that is not a proxy's, which changes
    /// nothing; [`SettingsEditError::Save`] when the choice could not be kept, so the one before
    /// stays in force; [`SettingsEditError::UnknownRow`] for a row or edit the page does not
    /// take.
    pub fn edit(self: &Arc<Self>, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let place = lock(&self.place).clone().ok_or_else(|| unknown_row(row))?;
        if !place.settings.can_keep() {
            return Err(SettingsEditError::Save {
                page: PAGE.id.to_owned(),
                reason: "this system has no settings folder".to_owned(),
            });
        }
        if authorities::owns(row) {
            let trusted = AuthoritySettings::beside(place.settings);
            authorities::edit(&trusted, row, edit)?;
            self.show(&lock(&self.shown).state);
            return Ok(());
        }
        let kept = place.settings.read();
        let (prefs, password) = match (row, edit) {
            (MODE, Edit::Choose(index)) => {
                let (mode, _) = *MODES.get(*index).ok_or_else(|| unknown_row(row))?;
                // Choosing again is the way out of a file that does not read.
                let kept = kept.unwrap_or_default();
                (ProxyPrefs { mode, ..kept }, None)
            }
            (ADDRESS, Edit::Text(text)) => {
                addressed(&kept.map_err(|error| save_error(&error))?, text)?
            }
            (PASSWORD, Edit::Action(FORGET)) => (
                ProxyPrefs {
                    has_password: false,
                    ..kept.map_err(|error| save_error(&error))?
                },
                Some(Password::Forget),
            ),
            _ => return Err(unknown_row(row)),
        };
        // The file first: until the password is kept too, the choice does not read, and
        // nothing connects.
        place
            .settings
            .write(&prefs)
            .map_err(|error| save_error(&error))?;
        tracing::info!(mode = ?prefs.mode, has_password = prefs.has_password, "proxy choice saved");
        if let Some(password) = password {
            *lock(&self.password) = Some(password);
        }
        self.settle();
        Ok(())
    }

    /// Bring the secret store up to the newest change, then say whether the choice can be used.
    fn settle(self: &Arc<Self>) {
        let Some(place) = lock(&self.place).clone() else {
            return;
        };
        let change = {
            let mut shown = lock(&self.shown);
            shown.change = shown.change.wrapping_add(1);
            shown.state = State::Checking;
            self.show(&shown.state);
            shown.change
        };
        let page = Arc::clone(self);
        let spawner = place.spawner.clone();
        spawner.spawn(async move {
            let storing = page.storing.lock().await;
            let password = lock(&page.password).take();
            let stored = match &password {
                Some(Password::Keep(address)) => {
                    keep_password(&*place.secrets, Some(address)).await
                }
                Some(Password::Forget) => keep_password(&*place.secrets, None).await,
                None => Ok(()),
            };
            let usable = place.settings.choice(&*place.secrets).await;
            let state = match (stored, usable) {
                (Ok(()), Ok(_)) => State::Ready,
                (Err(error @ ProxyError::ForgetPassword(_)), Ok(_)) => {
                    log_problem(&error);
                    State::NotForgotten(error.to_string())
                }
                (Err(error), _) | (Ok(()), Err(error)) => {
                    log_problem(&error);
                    State::Unusable(error.to_string())
                }
            };
            page.settled(change, state);
            drop(storing);
        });
    }

    /// Show how `change` ended, unless a newer one is under way.
    fn settled(&self, change: u64, state: State) {
        let mut shown = lock(&self.shown);
        if shown.change == change {
            shown.state = state;
            self.show(&shown.state);
        }
    }

    fn show(&self, state: &State) {
        let Some(place) = lock(&self.place).clone() else {
            return;
        };
        let rows = rows(
            &place.settings.read(),
            &AuthoritySettings::beside(place.settings),
            state,
        );
        lock(&self.settings).show(Page { info: PAGE, rows });
    }
}

/// `kept` with the address `text`, and what becomes of the password.
fn addressed(
    kept: &ProxyPrefs,
    text: &str,
) -> Result<(ProxyPrefs, Option<Password>), SettingsEditError> {
    if text.trim().is_empty() {
        let prefs = ProxyPrefs {
            address: String::new(),
            has_password: false,
            mode: kept.mode,
        };
        return Ok((prefs, Some(Password::Forget)));
    }
    let entered = ProxyAddress::parse(text).map_err(|error| SettingsEditError::Refused {
        page: PAGE.id.to_owned(),
        reason: error.to_string(),
    })?;
    let address = entered.without_password();
    // The page shows the address without its password, so sending it back unchanged keeps it.
    let same = kept.parsed().is_ok_and(|kept| kept == address);
    let has_password = entered.has_password() || (same && kept.has_password);
    let password = if entered.has_password() {
        Some(Password::Keep(entered))
    } else if has_password {
        None
    } else {
        Some(Password::Forget)
    };
    let prefs = ProxyPrefs {
        address: address.to_string(),
        has_password,
        mode: kept.mode,
    };
    Ok((prefs, password))
}

fn log_problem(error: &ProxyError) {
    tracing::warn!(%error, cause = ?std::error::Error::source(error), "the proxy choice has a problem");
}

fn unknown_row(row: &str) -> SettingsEditError {
    SettingsEditError::UnknownRow {
        page: PAGE.id.to_owned(),
        row: row.to_owned(),
    }
}

fn save_error(error: &SettingsError) -> SettingsEditError {
    SettingsEditError::Save {
        page: PAGE.id.to_owned(),
        reason: error.to_string(),
    }
}
