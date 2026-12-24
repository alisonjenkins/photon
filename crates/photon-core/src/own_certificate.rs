//! The person's own certificate, for a homeserver that lets in only those who show one.
//!
//! The settings file keeps the certificate, to show whose it is. The private key is in the secret
//! store alone, with a copy of the certificate it belongs to.

use photon_client::Authorities;
use photon_client::AuthoritiesError;
use photon_client::OwnCertificate;
use photon_client::OwnCertificateError;
use photon_platform::SecretStore;
use photon_platform::secret::SecretDeleteError;
use photon_platform::secret::SecretGetError;
use photon_platform::secret::SecretSetError;
use photon_platform::secret::SecretValue;
use serde::Deserialize;
use serde::Serialize;

use crate::authorities::FileError;
use crate::authorities::named_file;
use crate::proxy::ProxySettings;
use crate::settings;
use crate::settings::Setting;
use crate::settings::SettingsError;

/// The secret store's name for the certificate with its key.
const SECRET: &str = "network_own_certificate";

/// The kept certificate, without its key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnCertificatePrefs {
    /// PEM text, empty when there is none.
    pub certificates: String,
}

impl Setting for OwnCertificatePrefs {
    const KEY: &'static str = "own_certificate";
}

/// Why the person's certificate cannot be used or changed. Its text is for them.
#[derive(Debug, thiserror::Error)]
pub enum OwnCertificateSettingsError {
    #[error("the settings of your certificate cannot be read")]
    Settings(#[from] SettingsError),
    #[error("your kept certificate is damaged: {0}")]
    Kept(#[source] AuthoritiesError),
    #[error(transparent)]
    File(#[from] FileError),
    #[error("{0}")]
    Entered(#[from] OwnCertificateError),
    #[error("the private key of your certificate is missing; add its file again")]
    KeyMissing,
    #[error("the private key of your certificate could not be read from the keyring")]
    ReadKey(#[source] SecretGetError),
    #[error("the private key of your certificate could not be saved in the keyring")]
    SaveKey(#[source] SecretSetError),
    #[error("the private key of your old certificate could not be removed from the keyring")]
    ForgetKey(#[source] SecretDeleteError),
}

/// Reads and writes the certificate, beside the proxy choice.
#[derive(Clone, Debug)]
pub struct OwnCertificateSettings {
    beside: ProxySettings,
}

impl OwnCertificateSettings {
    #[must_use]
    pub const fn beside(proxy: ProxySettings) -> Self {
        Self { beside: proxy }
    }

    /// The certificate and those that vouch for it, without the key. Empty when there is none.
    ///
    /// # Errors
    /// [`OwnCertificateSettingsError`] when something is kept and does not read.
    pub fn read(&self) -> Result<Authorities, OwnCertificateSettingsError> {
        let Some((storage, dir)) = self.beside.place() else {
            return Ok(Authorities::default());
        };
        let kept = settings::read::<OwnCertificatePrefs>(&**storage, dir)?.unwrap_or_default();
        if kept.certificates.is_empty() {
            return Ok(Authorities::default());
        }
        Authorities::read(kept.certificates.as_bytes()).map_err(OwnCertificateSettingsError::Kept)
    }

    /// What to show a server that asks, with the key from `secrets`.
    ///
    /// # Errors
    /// [`OwnCertificateSettingsError`] when there is one and it cannot be used. The caller must
    /// not connect: the server would turn it away without saying why.
    pub async fn certificate(
        &self,
        secrets: &dyn SecretStore,
    ) -> Result<Option<OwnCertificate>, OwnCertificateSettingsError> {
        let chain = self.read()?;
        if chain.is_empty() {
            return Ok(None);
        }
        let secret = match secrets.get(SECRET).await {
            Ok(secret) => secret,
            Err(SecretGetError::NotFound { .. }) => {
                return Err(OwnCertificateSettingsError::KeyMissing);
            }
            Err(error) => return Err(OwnCertificateSettingsError::ReadKey(error)),
        };
        OwnCertificate::read(secret.expose())
            .ok()
            .filter(|kept| *kept.chain() == chain)
            .map(Some)
            .ok_or(OwnCertificateSettingsError::KeyMissing)
    }

    /// Read the certificate and key in the file at `path`, keeping nothing yet.
    ///
    /// # Errors
    /// [`OwnCertificateSettingsError`] when the file is not one of both.
    pub fn from_file(&self, path: &str) -> Result<OwnCertificate, OwnCertificateSettingsError> {
        let file = zeroize::Zeroizing::new(named_file(&self.beside, path)?);
        Ok(OwnCertificate::read(&file)?)
    }

    /// Keep `own` as the certificate to show, or none. Its key goes to [`keep_key`]: until it is
    /// there too, nothing connects.
    ///
    /// # Errors
    /// [`OwnCertificateSettingsError`] when that cannot be kept.
    pub fn write(&self, own: Option<&OwnCertificate>) -> Result<(), OwnCertificateSettingsError> {
        let (storage, dir) = self.beside.place().ok_or(FileError::NoPlace)?;
        let certificates = own.map(|own| own.chain().pem()).unwrap_or_default();
        settings::write(&**storage, dir, &OwnCertificatePrefs { certificates })?;
        Ok(())
    }
}

/// Keep the key of `own` in `secrets`, in place of any before it; with `None`, forget the one
/// there.
///
/// # Errors
/// [`OwnCertificateSettingsError`] when the store refuses.
pub async fn keep_key(
    secrets: &dyn SecretStore,
    own: Option<&OwnCertificate>,
) -> Result<(), OwnCertificateSettingsError> {
    match own {
        Some(own) => {
            let secret = SecretValue::new(own.secret_text().as_bytes().to_vec());
            secrets
                .set(SECRET, secret)
                .await
                .map_err(OwnCertificateSettingsError::SaveKey)
        }
        None => match secrets.delete(SECRET).await {
            Ok(()) | Err(SecretDeleteError::NotFound { .. }) => Ok(()),
            Err(error) => Err(OwnCertificateSettingsError::ForgetKey(error)),
        },
    }
}
