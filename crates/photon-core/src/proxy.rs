//! Which proxy the homeserver is reached through, as kept between starts.
//!
//! The settings file is the one place the choice lives, read again each time a client is built.
//! A choice that cannot be read or used is an error: connecting directly instead would show the
//! homeserver, or the network, what the person chose to hide.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use photon_client::ProxyAddress;
use photon_client::ProxyAddressError;
use photon_client::ProxyChoice;
use photon_platform::SecretStore;
use photon_platform::secret::SecretDeleteError;
use photon_platform::secret::SecretGetError;
use photon_platform::secret::SecretSetError;
use photon_platform::secret::SecretValue;
use serde::Deserialize;
use serde::Serialize;

use crate::settings;
use crate::settings::Setting;
use crate::settings::SettingsError;
use crate::settings::SettingsStorage;

/// The secret store's name for the whole address, kept only when it has a password.
const SECRET: &str = "network_proxy";

/// Which of the three ways to connect was chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
    Proxy,
}

/// The choice as its file keeps it. The password is not here, only whether there is one.
///
/// A file without a `mode` does not read, unlike other settings: taking it for the default
/// could connect directly for somebody who chose a proxy.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyPrefs {
    pub mode: ProxyMode,
    /// Empty when none was entered.
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub has_password: bool,
}

/// Leaves the address out: a file edited by hand may hold a password in it.
impl fmt::Debug for ProxyPrefs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyPrefs")
            .field("mode", &self.mode)
            .field("has_address", &!self.address.is_empty())
            .field("has_password", &self.has_password)
            .finish_non_exhaustive()
    }
}

impl Setting for ProxyPrefs {
    const KEY: &'static str = "network";
}

impl ProxyPrefs {
    /// The address, without a password.
    ///
    /// # Errors
    /// [`ProxyError`] when there is none or it is not one this app writes.
    pub fn parsed(&self) -> Result<ProxyAddress, ProxyError> {
        if self.address.is_empty() {
            return Err(ProxyError::NoAddress);
        }
        let address = ProxyAddress::parse(&self.address)?;
        if address.has_password() {
            return Err(ProxyError::PasswordInFile);
        }
        Ok(address)
    }
}

/// Why the chosen proxy cannot be used. Its text is for the person and never holds a password.
#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error("the network settings cannot be read")]
    Settings(#[from] SettingsError),
    #[error("no proxy address is entered")]
    NoAddress,
    #[error("the proxy address is not valid: {0}")]
    Address(#[from] ProxyAddressError),
    #[error("the network settings file holds a password; enter the proxy address again")]
    PasswordInFile,
    #[error("the proxy's password is missing; enter the address with its password again")]
    PasswordMissing,
    #[error("the proxy's password could not be read from the keyring")]
    ReadPassword(#[source] SecretGetError),
    #[error("the proxy's password could not be saved in the keyring")]
    SavePassword(#[source] SecretSetError),
    #[error("the proxy's old password could not be removed from the keyring")]
    ForgetPassword(#[source] SecretDeleteError),
}

/// Reads and writes the choice.
#[derive(Clone)]
pub struct ProxySettings {
    place: Option<(Arc<dyn SettingsStorage>, PathBuf)>,
}

impl fmt::Debug for ProxySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxySettings")
            .field("dir", &self.place.as_ref().map(|(_, dir)| dir))
            .finish_non_exhaustive()
    }
}

impl ProxySettings {
    /// The choice kept in `dir`. With no `dir` nothing is kept and the system decides.
    #[must_use]
    pub fn kept_in(storage: Arc<dyn SettingsStorage>, dir: Option<PathBuf>) -> Self {
        Self {
            place: dir.map(|dir| (storage, dir)),
        }
    }

    /// Always the system's own settings, for a build that cannot choose, such as the browser's.
    #[must_use]
    pub const fn system() -> Self {
        Self { place: None }
    }

    /// Whether a choice can be kept at all.
    #[must_use]
    pub const fn can_keep(&self) -> bool {
        self.place.is_some()
    }

    /// Where the network settings are kept.
    pub(crate) const fn place(&self) -> Option<&(Arc<dyn SettingsStorage>, PathBuf)> {
        self.place.as_ref()
    }

    /// The kept choice as it stands in the file.
    ///
    /// # Errors
    /// [`SettingsError`] when a file exists and cannot be read.
    pub fn read(&self) -> Result<ProxyPrefs, SettingsError> {
        let Some((storage, dir)) = &self.place else {
            return Ok(ProxyPrefs::default());
        };
        Ok(settings::read::<ProxyPrefs>(&**storage, dir)?.unwrap_or_default())
    }

    /// Keep `prefs`. Without a place to keep it, nothing happens.
    ///
    /// # Errors
    /// [`SettingsError`] when the file cannot be written.
    pub fn write(&self, prefs: &ProxyPrefs) -> Result<(), SettingsError> {
        match &self.place {
            Some((storage, dir)) => settings::write(&**storage, dir, prefs),
            None => Ok(()),
        }
    }

    /// What requests go through now, with the password from `secrets`.
    ///
    /// # Errors
    /// [`ProxyError`] when the choice cannot be read or used. The caller must not connect.
    pub async fn choice(&self, secrets: &dyn SecretStore) -> Result<ProxyChoice, ProxyError> {
        let prefs = self.read()?;
        match prefs.mode {
            ProxyMode::System => Ok(ProxyChoice::System),
            ProxyMode::Direct => Ok(ProxyChoice::Direct),
            ProxyMode::Proxy => {
                let address = prefs.parsed()?;
                if prefs.has_password {
                    with_password(&address, secrets).await
                } else {
                    Ok(address)
                }
                .map(ProxyChoice::Through)
            }
        }
    }
}

/// `address` with its password. A secret kept for another address is not used: its password
/// would go to a proxy it was not entered for.
async fn with_password(
    address: &ProxyAddress,
    secrets: &dyn SecretStore,
) -> Result<ProxyAddress, ProxyError> {
    let secret = match secrets.get(SECRET).await {
        Ok(secret) => secret,
        Err(SecretGetError::NotFound { .. }) => return Err(ProxyError::PasswordMissing),
        Err(error) => return Err(ProxyError::ReadPassword(error)),
    };
    std::str::from_utf8(secret.expose())
        .ok()
        .and_then(|text| ProxyAddress::parse(text).ok())
        .filter(|whole| whole.has_password() && whole.without_password() == *address)
        .ok_or(ProxyError::PasswordMissing)
}

/// Keep the password of `address` in `secrets`, in place of any before it; with `None`, forget
/// the one there.
///
/// # Errors
/// [`ProxyError`] when the store refuses.
pub async fn keep_password(
    secrets: &dyn SecretStore,
    address: Option<&ProxyAddress>,
) -> Result<(), ProxyError> {
    match address {
        Some(address) => {
            let secret = SecretValue::new(address.secret_text().as_bytes().to_vec());
            secrets
                .set(SECRET, secret)
                .await
                .map_err(ProxyError::SavePassword)
        }
        None => match secrets.delete(SECRET).await {
            Ok(()) | Err(SecretDeleteError::NotFound { .. }) => Ok(()),
            Err(error) => Err(ProxyError::ForgetPassword(error)),
        },
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail loudly")]
mod tests {
    use std::path::Path;

    use futures_util::FutureExt;
    use photon_platform::fake::FakeSecretStore;

    use super::*;
    use crate::settings::MemoryStorage;
    use crate::settings::setting_path;

    const DIR: &str = "/settings";

    fn kept() -> (Arc<MemoryStorage>, ProxySettings) {
        let storage = Arc::new(MemoryStorage::default());
        let place: Arc<dyn SettingsStorage> = storage.clone();
        let settings = ProxySettings::kept_in(place, Some(PathBuf::from(DIR)));
        (storage, settings)
    }

    fn choice(
        settings: &ProxySettings,
        secrets: &FakeSecretStore,
    ) -> Result<ProxyChoice, ProxyError> {
        settings
            .choice(secrets)
            .now_or_never()
            .expect("the fakes answer at once")
    }

    fn address(text: &str) -> ProxyAddress {
        ProxyAddress::parse(text).expect("a proxy address")
    }

    fn proxied(address: &str, has_password: bool) -> ProxyPrefs {
        ProxyPrefs {
            mode: ProxyMode::Proxy,
            address: address.to_owned(),
            has_password,
        }
    }

    #[test]
    fn nothing_kept_follows_the_system() {
        let secrets = FakeSecretStore::default();
        assert_eq!(
            choice(&kept().1, &secrets).expect("a choice"),
            ProxyChoice::System
        );
        assert_eq!(
            choice(&ProxySettings::system(), &secrets).expect("a choice"),
            ProxyChoice::System
        );
    }

    #[test]
    fn a_file_that_does_not_read_is_an_error_and_not_the_system() {
        for bytes in [
            "",
            "not json",
            "{}",
            r#"{"address":"socks5h://127.0.0.1:9050"}"#,
            r#"{"mode":"tor"}"#,
        ] {
            let (storage, settings) = kept();
            storage
                .write(
                    &setting_path::<ProxyPrefs>(Path::new(DIR)),
                    bytes.as_bytes(),
                )
                .expect("written");
            let read = choice(&settings, &FakeSecretStore::default());
            assert!(
                matches!(read, Err(ProxyError::Settings(_))),
                "{bytes}: {read:?}"
            );
        }
    }

    #[test]
    fn a_proxy_that_is_not_fully_set_up_is_an_error() {
        let (_, settings) = kept();
        let secrets = FakeSecretStore::default();
        for (prefs, error) in [
            (proxied("", false), "no proxy address is entered"),
            (
                proxied("127.0.0.1:9050", false),
                "the proxy address is not valid: the address must start with http://, https://, socks5:// or socks5h://",
            ),
            (
                proxied("http://me:hunter2@proxy:1", false),
                "the network settings file holds a password; enter the proxy address again",
            ),
            (
                proxied("http://me@proxy:1", true),
                "the proxy's password is missing; enter the address with its password again",
            ),
        ] {
            settings.write(&prefs).expect("written");
            let refused = choice(&settings, &secrets).expect_err("an unusable proxy");
            assert_eq!(refused.to_string(), error);
            assert!(!format!("{refused:?} {prefs:?}").contains("hunter2"));
        }
    }

    #[test]
    fn the_password_comes_from_the_secret_store_and_only_for_its_own_address() {
        let (storage, settings) = kept();
        let secrets = FakeSecretStore::default();
        let whole = address("http://me:hunter2@proxy.example:3128");
        keep_password(&secrets, Some(&whole))
            .now_or_never()
            .expect("the fakes answer at once")
            .expect("kept");

        settings
            .write(&proxied(&whole.to_string(), true))
            .expect("written");
        assert_eq!(
            choice(&settings, &secrets).expect("a choice"),
            ProxyChoice::Through(whole)
        );
        let file = storage
            .read(&setting_path::<ProxyPrefs>(Path::new(DIR)))
            .expect("read")
            .expect("a file");
        assert!(!String::from_utf8_lossy(&file).contains("hunter2"));

        settings
            .write(&proxied("http://me@other.example:3128", true))
            .expect("written");
        assert!(matches!(
            choice(&settings, &secrets),
            Err(ProxyError::PasswordMissing)
        ));
    }
}
