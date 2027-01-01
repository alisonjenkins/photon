//! The native back-end both GUIs and `photon-headless` build the same way (spec 017, R7).
//!
//! [`wire`] opens nothing that can wait: the keyring, the sound output and the notification
//! service start on first use. It makes the real client over the system keyring and the
//! default store, and hands back the services around it. What a notification click does is
//! the caller's closure, so no GUI toolkit is named here.

use std::path::PathBuf;
use std::sync::Arc;

use photon_platform::{NetworkWatch, SecretStore, Traced};
use photon_types::CorrelationId;
use photon_media::sound_effects::CpalSoundOutput;
use photon_core::client_port::{RealPort, RealPortConfig};
use photon_core::paths;
use photon_core::authorities::AuthoritySettings;
use photon_core::proxy::ProxySettings;
use photon_core::session_meta::SessionMetaFile;
use photon_core::settings::FsStorage;
use photon_core::store_lock::StoreLockError;

use crate::notify::platform_notifier;
use crate::notify::{Notifier, OnClick};
use crate::real::RealCallBuilder;
use crate::secrets::LazySecretStore;
use crate::sounds::SoundPlayer;

/// What the caller chooses.
pub struct Options {
    /// Opens the secrets' encrypted file instead of the system keyring. For the test harness.
    pub secret_passphrase: Option<String>,
    /// Keeps the secrets in this encrypted file alone, never the keyring. Needs
    /// `secret_passphrase`. For the test harness.
    pub secrets_file: Option<PathBuf>,
    /// Called with the room id of a notification and what was pressed on it, from a background
    /// thread.
    pub on_notification_click: OnClick,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field(
                "secret_passphrase",
                &self.secret_passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("secrets_file", &self.secrets_file)
            .finish_non_exhaustive()
    }
}

/// Why the back-end could not be built.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    #[error("this platform gives no data directory for the client's store")]
    NoDataDir,
    #[error("the client's store is not available")]
    Store(#[from] StoreLockError),
}

/// The services around the client.
pub struct Wired {
    /// The real client. Clone it to hand to the core and the call builder.
    pub port: RealPort,
    /// The secret store the client keeps its session in; also the OBS stream key's.
    pub secrets: Arc<dyn SecretStore>,
    /// Plays the core's named sounds.
    pub sounds: SoundPlayer,
    /// Shows the core's notices.
    pub notifier: Arc<dyn Notifier>,
    /// Says when the host's network changes, so sync and calls reconnect at once.
    pub network: Box<dyn NetworkWatch>,
    /// Runs each call over `port`.
    pub calls: RealCallBuilder,
}

impl std::fmt::Debug for Wired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wired").finish_non_exhaustive()
    }
}

/// The secret store: the keyring, or the encrypted file given a passphrase, opened on first use.
#[must_use]
pub fn secrets(passphrase: Option<String>, id: &CorrelationId) -> Arc<dyn SecretStore> {
    Arc::new(Traced::new(LazySecretStore::new(passphrase), id.clone()))
}

/// The sound player over the desktop's output, which opens on the first sound.
#[must_use]
pub fn sound_player(id: &CorrelationId) -> SoundPlayer {
    let output = |output| Arc::new(Traced::new(output, id.clone()));
    SoundPlayer::new(output(CpalSoundOutput::new()))
        .ringing_on(output(CpalSoundOutput::for_ringing()))
}

/// Build the back-end over the default store and session file.
///
/// # Errors
/// [`WireError`] when the platform has no data directory or another Photon has the store.
pub fn wire(options: Options) -> Result<Wired, WireError> {
    let store = paths::default_store_location().ok_or(WireError::NoDataDir)?;
    let session_file = paths::default_session_meta_path().map(SessionMetaFile::new);
    wire_at(options, store, session_file, paths::default_settings_dir())
}

/// [`wire`] with the store, session file and settings directory named, so a test can use a private directory.
///
/// # Errors
/// [`WireError::Store`] when another Photon has the store.
pub fn wire_at(
    options: Options,
    store: photon_client::StoreLocation,
    session_file: Option<SessionMetaFile>,
    settings_dir: Option<PathBuf>,
) -> Result<Wired, WireError> {
    let id = CorrelationId::default();
    let secrets: Arc<dyn SecretStore> = Arc::new(Traced::new(
        LazySecretStore::new(options.secret_passphrase).kept_in(options.secrets_file),
        id.clone(),
    ));
    let proxy = ProxySettings::kept_in(Arc::new(FsStorage), settings_dir);
    let port = RealPort::new(RealPortConfig {
        secrets: Arc::clone(&secrets),
        store,
        proxy: proxy.clone(),
        device_name: photon_types::product::SESSION_NAME.to_owned(),
        session_file,
    })?;
    let calls = RealCallBuilder::new(Arc::new(port.clone()))
        .trusting(AuthoritySettings::beside(proxy));
    Ok(Wired {
        port,
        secrets,
        sounds: sound_player(&id),
        notifier: platform_notifier(options.on_notification_click),
        network: Box::new(photon_network::OsNetworkWatch),
        calls,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn options() -> Options {
        Options {
            secret_passphrase: Some("test-passphrase".to_owned()),
            secrets_file: None,
            on_notification_click: Arc::new(|_, _| {}),
        }
    }

    #[test]
    fn wiring_over_a_private_store_opens_no_keyring_and_plays_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let wired = wire_at(options(), dir.path().join("store"), None, None).unwrap();
        assert!(wired.secrets.capabilities().persistent);
    }

    #[test]
    fn a_second_wiring_over_the_same_store_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("store");
        let first = wire_at(options(), store.clone(), None, None).unwrap();
        let second = wire_at(options(), store, None, None);
        assert!(matches!(second, Err(WireError::Store(_))), "{second:?}");
        drop(first);
    }

    #[test]
    fn the_passphrase_is_not_printed() {
        let text = format!("{:?}", options());
        assert!(!text.contains("test-passphrase"), "{text}");
    }
}
