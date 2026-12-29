//! The OBS page: on or off, the port, and what to paste into OBS.
//!
//! What it keeps is [`ObsWhipPrefs`], saved like any other setting, plus the stream key,
//! which lives in the secret store and never in a settings file. Both are copied into
//! [`ObsWhipShared`] whenever either changes, so the next share asked for uses them.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::events::CopyText;
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_api::share::{ObsEndpointVm, ObsKeyState};
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::calls::CallShared;
use crate::obs::keys::{self, StreamKeyStore};
use crate::obs::{DEFAULT_PORT, ObsWhipConfig, ObsWhipShared, StreamKey};
use crate::runtime::Spawner;
use crate::settings::{Applied, Setting, SettingsError, SettingsService};

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "obs",
    title: "OBS",
    group: PageGroup::Calls,
    order: 60,
};

/// The lowest port offered: those below need privileges on most systems.
pub const MIN_PORT: u16 = 1024;

const ENABLED: &str = "enabled";
const PORT: &str = "port";
const SERVER: &str = "server";
const KEY: &str = "key";
const COPY_SERVER: &str = "copy_server";
const COPY_KEY: &str = "copy_key";
const REGENERATE: &str = "regenerate";

/// What the OBS page keeps in its settings file. The key is not here: it is a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsWhipPrefs {
    pub enabled: bool,
    pub port: u16,
}

impl Default for ObsWhipPrefs {
    fn default() -> Self {
        let config = ObsWhipConfig::default();
        Self {
            enabled: config.enabled,
            port: config.port,
        }
    }
}

impl Setting for ObsWhipPrefs {
    const KEY: &'static str = "obs_whip";

    fn sanitised(self) -> Self {
        Self {
            port: if self.port < MIN_PORT {
                DEFAULT_PORT
            } else {
                self.port
            },
            ..self
        }
    }
}

/// The stream key as the page knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObsKey {
    pub key: Option<StreamKey>,
    /// Why there is no key, when making or reading it failed.
    pub problem: Option<String>,
}

/// The address OBS streams to.
#[must_use]
pub fn server_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/whip")
}

/// The key as shown: enough to recognise it, not enough to read it over a shoulder.
fn masked(key: &StreamKey) -> String {
    let shown: String = key
        .expose()
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("••••••••{shown}")
}

/// The page's rows.
#[must_use]
pub fn rows(prefs: ObsWhipPrefs, key: &ObsKey) -> Vec<Row> {
    let key_row = match (&key.key, &key.problem) {
        (Some(key), _) => Row::value(KEY, "Stream key", masked(key))
            .hint("OBS's \"Bearer Token\". Anyone with it can share into your calls from this computer.")
            .action(COPY_KEY, "Copy")
            .action(REGENERATE, "Make a new key"),
        (None, Some(problem)) => Row::value(KEY, "Stream key", tr!("none"))
            .hint(format!("No key: {problem}."))
            .action(REGENERATE, "Try again"),
        (None, None) => Row::value(KEY, "Stream key", tr!("making one…")),
    };
    vec![
        Row::toggle(ENABLED, "Share from OBS", prefs.enabled).hint(
            "Lets a call share what OBS streams, unchanged. Photon listens only while you are \
             in a call.",
        ),
        Row::number(
            PORT,
            "Port",
            i64::from(prefs.port),
            i64::from(MIN_PORT)..=i64::from(u16::MAX),
        )
        .hint("Change it if another app uses this one."),
        Row::value(SERVER, "Server", server_url(prefs.port)).action(COPY_SERVER, "Copy"),
        key_row,
        Row::note("how", "In OBS").hint(
            "Settings › Stream: Service \"WHIP\", Server and Bearer Token from above. Then, in a \
             call, press Start Streaming in OBS and Share OBS in Photon, in either order.",
        ),
        Row::note("audio", "Audio").hint(
            "The call hears OBS's own mix. Leave Photon out of OBS's audio sources, or people \
             hear themselves.",
        ),
        Row::note("keyframes", "Keyframes").hint(
            "In OBS's Output settings, a Keyframe Interval of 1 or 2 s starts the share quickly; \
             on auto, the first picture can take 8 s.",
        ),
        Row::note("bitrate", "Bitrate")
            .hint("Everyone receives what OBS sends. Around 6 Mbps or less suits most calls."),
    ]
}

/// What the call's view model shows of the page: `None` while sharing from OBS is off. The key
/// is never in it, only whether there is one.
#[must_use]
pub fn endpoint_of(prefs: ObsWhipPrefs, key: &ObsKey) -> Option<ObsEndpointVm> {
    prefs.enabled.then(|| ObsEndpointVm {
        server: server_url(prefs.port),
        key: match (&key.key, &key.problem) {
            (Some(_), _) => ObsKeyState::Ready,
            (None, Some(problem)) => ObsKeyState::Missing {
                reason: problem.clone(),
            },
            (None, None) => ObsKeyState::Making,
        },
    })
}

/// Where the key is kept and the runtime that reads it, once the frontend has handed them in.
struct KeyPlace {
    store: Arc<dyn StreamKeyStore>,
    spawner: Spawner,
}

/// Keeps the OBS page and [`ObsWhipShared`] in step with the kept choices and the key.
pub struct ObsPage {
    settings: Mutex<Arc<SettingsService>>,
    /// The key as known. Its lock is held while the page is shown, so two changes racing
    /// cannot leave the older one on screen.
    key: Mutex<ObsKey>,
    place: Mutex<Option<KeyPlace>>,
    shared: ObsWhipShared,
    /// The call service told where OBS is pointed at each change.
    calls: Mutex<Option<Arc<CallShared>>>,
}

impl std::fmt::Debug for ObsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ObsPage")
            .field("shared", &self.shared)
            .finish_non_exhaustive()
    }
}

impl ObsPage {
    /// The page, shown at once in `settings` with the choices kept there and no key yet.
    #[must_use]
    pub fn new(settings: Arc<SettingsService>) -> Self {
        settings.keep::<ObsWhipPrefs>();
        let page = Self {
            settings: Mutex::new(settings),
            key: Mutex::new(ObsKey::default()),
            place: Mutex::new(None),
            shared: ObsWhipShared::default(),
            calls: Mutex::new(None),
        };
        page.show(&page.lock_key());
        page
    }

    /// Keep the choices in `settings`, and show the page there, from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        settings.keep::<ObsWhipPrefs>();
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        let key = self.lock_key();
        self.show(&key);
        drop(key);
    }

    /// Tell `calls` where OBS is pointed, now and at each change.
    pub fn use_calls(&self, calls: Arc<CallShared>) {
        *self.calls.lock().unwrap_or_else(PoisonError::into_inner) = Some(calls);
        let key = self.lock_key();
        self.show(&key);
        drop(key);
    }

    /// What the call's WHIP endpoint reads at each share.
    #[must_use]
    pub const fn shared(&self) -> &ObsWhipShared {
        &self.shared
    }

    /// Read the kept key, or make one, from the store on the runtime `place` names. With no
    /// place the page says the key has nowhere to be kept.
    pub fn start(self: &Arc<Self>, place: Option<(Arc<dyn StreamKeyStore>, Spawner)>) {
        let Some((store, spawner)) = place else {
            tracing::info!("obs: no secret store; no stream key");
            self.set_key(ObsKey {
                key: None,
                problem: Some("this system has no secret store to keep it in".to_owned()),
            });
            return;
        };
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(KeyPlace { store, spawner });
        self.fetch_key(false);
    }

    /// Applies `edit` to `row`. A copy returns the text for the frontend's clipboard.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] for a row or edit the page does not take, a port
    /// out of range among them; [`SettingsEditError::Save`] when the choice could not be
    /// kept, though it still applies until the next start.
    pub fn edit(
        self: &Arc<Self>,
        row: &str,
        edit: &Edit,
    ) -> Result<Option<CopyText>, SettingsEditError> {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let prefs = prefs_in(&settings);
        let saved = match (row, edit) {
            (ENABLED, Edit::Toggle(on)) => settings.set(&ObsWhipPrefs {
                enabled: *on,
                ..prefs
            }),
            (PORT, Edit::Number(number)) => {
                match u16::try_from(*number).ok().filter(|port| *port >= MIN_PORT) {
                    Some(port) => settings.set(&ObsWhipPrefs { port, ..prefs }),
                    None => return Err(unknown_row(row)),
                }
            }
            (SERVER, Edit::Action(COPY_SERVER)) => {
                return Ok(Some(CopyText::new(server_url(prefs.port))));
            }
            (KEY, Edit::Action(COPY_KEY)) => {
                let current = self.lock_key().key.clone();
                return current
                    .map(|current| Some(CopyText::new(current.expose().to_owned())))
                    .ok_or_else(|| unknown_row(row));
            }
            (KEY, Edit::Action(REGENERATE)) => {
                tracing::info!("obs: making a new stream key");
                self.set_key(ObsKey::default());
                self.fetch_key(true);
                return Ok(None);
            }
            _ => return Err(unknown_row(row)),
        };
        if !matches!(saved, Ok(Applied::Unchanged)) {
            let key = self.lock_key();
            self.show(&key);
            drop(key);
        }
        saved.map(|_| None).map_err(|error| saved_error(&error))
    }

    /// Read or remake the key off the caller's thread. Without a place to keep it, the page
    /// says so.
    fn fetch_key(self: &Arc<Self>, remake: bool) {
        let place = self.place.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(KeyPlace { store, spawner }) = place.as_ref() else {
            drop(place);
            self.set_key(ObsKey {
                key: None,
                problem: Some("this system has no secret store to keep it in".to_owned()),
            });
            return;
        };
        let (store, spawner) = (Arc::clone(store), spawner.clone());
        drop(place);
        let page = Arc::clone(self);
        spawner.spawn(async move {
            let made = if remake {
                keys::remake(&*store).await
            } else {
                keys::load_or_make(&*store).await
            };
            page.set_key(match made {
                Ok(made) => ObsKey {
                    key: Some(made),
                    problem: None,
                },
                Err(error) => {
                    tracing::warn!(%error, "obs: no stream key");
                    ObsKey {
                        key: None,
                        problem: Some(error.to_string()),
                    }
                }
            });
        });
    }

    fn set_key(&self, found: ObsKey) {
        let mut key = self.lock_key();
        if *key != found {
            *key = found;
            self.show(&key);
        }
        drop(key);
    }

    fn lock_key(&self) -> std::sync::MutexGuard<'_, ObsKey> {
        self.key.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Shows the page and hands the calls the config. The caller holds the lock on
    /// [`Self::key`] and passes what it guards.
    fn show(&self, key: &ObsKey) {
        let settings = Arc::clone(&self.settings.lock().unwrap_or_else(PoisonError::into_inner));
        let prefs = prefs_in(&settings);
        settings.show(Page {
            info: PAGE,
            rows: rows(prefs, key),
        });
        self.shared.set(ObsWhipConfig {
            enabled: prefs.enabled,
            port: prefs.port,
            key: key.key.clone(),
        });
        let calls = self
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(calls) = calls {
            calls.show_obs(endpoint_of(prefs, key));
        }
    }
}

/// The choices kept in `settings`.
fn prefs_in(settings: &SettingsService) -> ObsWhipPrefs {
    settings.value::<ObsWhipPrefs>().unwrap_or_default()
}

fn unknown_row(row: &str) -> SettingsEditError {
    SettingsEditError::UnknownRow {
        page: PAGE.id.to_owned(),
        row: row.to_owned(),
    }
}

fn saved_error(error: &SettingsError) -> SettingsEditError {
    SettingsEditError::Save {
        page: PAGE.id.to_owned(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, reason = "tests index lists they just built")]
mod tests {
    use photon_api::settings::Control;

    use super::*;

    use crate::settings::parse;

    fn key(secret: &str) -> ObsKey {
        ObsKey {
            key: Some(StreamKey::from_secret(secret.to_owned())),
            problem: None,
        }
    }

    #[test]
    fn the_endpoint_is_off_with_the_page_and_never_holds_the_key() {
        let prefs = ObsWhipPrefs::default();
        assert_eq!(
            endpoint_of(
                ObsWhipPrefs {
                    enabled: false,
                    ..prefs
                },
                &key("s3cret")
            ),
            None
        );
        let shown = endpoint_of(prefs, &key("s3cret"));
        assert_eq!(
            shown.as_ref().map(|e| e.key.clone()),
            Some(ObsKeyState::Ready)
        );
        assert_eq!(
            shown.as_ref().map(|e| e.server.as_str()),
            Some("http://127.0.0.1:8189/whip")
        );
        assert!(!format!("{shown:?}").contains("s3cret"));
    }

    #[test]
    fn the_endpoint_says_when_the_key_is_being_made_or_cannot_be() {
        let prefs = ObsWhipPrefs::default();
        let state = |key: &ObsKey| endpoint_of(prefs, key).map(|e| e.key);
        assert_eq!(state(&ObsKey::default()), Some(ObsKeyState::Making));
        let missing = ObsKey {
            key: None,
            problem: Some("no store".to_owned()),
        };
        assert_eq!(
            state(&missing),
            Some(ObsKeyState::Missing {
                reason: "no store".to_owned()
            })
        );
    }

    #[test]
    fn a_page_tells_the_calls_where_obs_is_pointed() {
        let calls = Arc::new(CallShared::new());
        let page = page();
        page.use_calls(Arc::clone(&calls));
        let shown = calls.vm().snapshot().obs_endpoint.clone();
        assert_eq!(shown.map(|e| e.key), Some(ObsKeyState::Making));
        page.set_key(key("s3cret"));
        assert_eq!(
            calls
                .vm()
                .snapshot()
                .obs_endpoint
                .as_ref()
                .map(|e| e.key.clone()),
            Some(ObsKeyState::Ready)
        );
    }

    fn row<'a>(rows: &'a [Row], id: &str) -> Option<&'a Row> {
        rows.iter().find(|row| row.id == id)
    }

    #[test]
    fn on_by_default_at_8189_and_a_low_port_from_a_file_is_put_back() {
        assert_eq!(
            ObsWhipPrefs::default(),
            ObsWhipPrefs {
                enabled: true,
                port: 8189
            }
        );
        let read = parse::<ObsWhipPrefs>(br#"{"port": 80}"#);
        assert_eq!(read.ok().map(|prefs| prefs.port), Some(8189));
        assert_eq!(ObsWhipPrefs::KEY, "obs_whip");
    }

    #[test]
    fn the_page_shows_the_server_and_hides_most_of_the_key() {
        let rows_out = rows(ObsWhipPrefs::default(), &key("0123456789abcdef"));
        let server = row(&rows_out, SERVER).map(|r| r.control.clone());
        assert_eq!(
            server,
            Some(Control::Value("http://127.0.0.1:8189/whip".to_owned()))
        );
        let shown = row(&rows_out, KEY).map(|r| r.control.clone());
        assert_eq!(shown, Some(Control::Value("••••••••cdef".to_owned())));
        assert!(!format!("{rows_out:?}").contains("0123456789ab"));
    }

    #[test]
    fn a_missing_key_says_why_and_offers_to_try_again() {
        let rows_out = rows(
            ObsWhipPrefs::default(),
            &ObsKey {
                key: None,
                problem: Some("the store is locked".to_owned()),
            },
        );
        let key_row = row(&rows_out, KEY);
        assert!(key_row.is_some_and(|r| r.hint.as_deref() == Some("No key: the store is locked.")));
        assert!(key_row.is_some_and(|r| r.actions.iter().any(|a| a.id == REGENERATE)));
    }

    fn page() -> Arc<ObsPage> {
        Arc::new(ObsPage::new(Arc::new(SettingsService::in_memory(|| {}))))
    }

    #[test]
    fn edits_reach_the_calls_config() {
        let page = page();
        assert!(page.edit(ENABLED, &Edit::Toggle(false)).is_ok());
        assert!(page.edit(PORT, &Edit::Number(9000)).is_ok());
        let config = page.shared().get();
        assert!(!config.enabled);
        assert_eq!(config.port, 9000);
        assert!(page.edit(PORT, &Edit::Number(80)).is_err());
        assert_eq!(page.shared().get().port, 9000);
    }

    #[test]
    fn copying_gives_the_whole_key_then_the_server() {
        let page = page();
        page.set_key(key("0123456789abcdef"));
        let copied = page.edit(KEY, &Edit::Action(COPY_KEY)).ok().flatten();
        assert_eq!(
            copied.as_ref().map(CopyText::expose),
            Some("0123456789abcdef")
        );
        let copied = page.edit(SERVER, &Edit::Action(COPY_SERVER)).ok().flatten();
        assert_eq!(
            copied.as_ref().map(CopyText::expose),
            Some("http://127.0.0.1:8189/whip")
        );
        assert_eq!(
            page.shared().get().key.as_ref().map(StreamKey::expose),
            Some("0123456789abcdef")
        );
    }

    #[test]
    fn without_a_secret_store_the_page_says_so() {
        let page = page();
        page.start(None);
        let key = page.lock_key().clone();
        assert_eq!(key.key, None);
        assert_eq!(
            key.problem.as_deref(),
            Some("this system has no secret store to keep it in")
        );
        assert!(page.edit(KEY, &Edit::Action(COPY_KEY)).is_err());
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn the_key_is_made_once_and_kept_in_the_store() {
        use photon_platform::fake::FakeSecretStore;

        use crate::obs::keys::SecretStreamKeys;

        let executor = crate::runtime::Executor::new().expect("a runtime");
        let store: Arc<dyn StreamKeyStore> =
            Arc::new(SecretStreamKeys::new(FakeSecretStore::default()));
        let page = page();
        page.start(Some((Arc::clone(&store), executor.spawner())));
        let made = wait_for_key(&page);
        assert_eq!(made.as_ref().map(|k| k.expose().len()), Some(64));

        let again = self::page();
        again.start(Some((store, executor.spawner())));
        assert_eq!(wait_for_key(&again), made);
        assert_eq!(again.shared().get().key, made);
    }

    /// The key once the background read has finished, within a few seconds.
    fn wait_for_key(page: &ObsPage) -> Option<StreamKey> {
        for _ in 0..500 {
            let found = page.lock_key().key.clone();
            if found.is_some() {
                return found;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }
}
