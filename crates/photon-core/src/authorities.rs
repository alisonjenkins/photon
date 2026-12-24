//! The certificate authorities the person added for their own homeserver, kept between starts.
//!
//! Their certificates are copied out of the file the person names, so moving it breaks nothing.
//! Only certificates are copied: a private key in the same file stays where it is.

use std::path::Path;
use std::path::PathBuf;

use photon_client::Authorities;
use photon_client::AuthoritiesError;
use serde::Deserialize;
use serde::Serialize;

use crate::proxy::ProxySettings;
use crate::settings;
use crate::settings::Setting;
use crate::settings::SettingsError;

/// The kept certificates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityPrefs {
    /// PEM text, empty when none was added.
    pub certificates: String,
}

impl Setting for AuthorityPrefs {
    const KEY: &'static str = "certificate_authorities";
}

/// Why the added authorities cannot be used or changed. Its text is for the person.
#[derive(Debug, thiserror::Error)]
pub enum AuthorityError {
    #[error("the certificate settings cannot be read")]
    Settings(#[from] SettingsError),
    #[error("the kept certificate authority is damaged: {0}")]
    Kept(#[source] AuthoritiesError),
    #[error(transparent)]
    File(#[from] FileError),
    #[error("{0}")]
    Entered(#[from] AuthoritiesError),
}

/// Why the file somebody named was not read. Its text is for the person.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("the file's whole path is needed, such as /home/me/ca.pem")]
    NotAPath,
    #[error("there is no such file")]
    Missing,
    #[error("the file cannot be read")]
    Read(#[source] std::io::Error),
    #[error("this system has no settings folder")]
    NoPlace,
}

/// Reads and writes the added authorities, beside the proxy choice.
#[derive(Clone, Debug)]
pub struct AuthoritySettings {
    beside: ProxySettings,
}

impl AuthoritySettings {
    #[must_use]
    pub const fn beside(proxy: ProxySettings) -> Self {
        Self { beside: proxy }
    }

    /// What is trusted beside the system's own authorities.
    ///
    /// # Errors
    /// [`AuthorityError`] when something is kept and cannot be used.
    pub fn read(&self) -> Result<Authorities, AuthorityError> {
        let Some((storage, dir)) = self.beside.place() else {
            return Ok(Authorities::default());
        };
        let kept = settings::read::<AuthorityPrefs>(&**storage, dir)?.unwrap_or_default();
        if kept.certificates.is_empty() {
            return Ok(Authorities::default());
        }
        Authorities::read(kept.certificates.as_bytes()).map_err(AuthorityError::Kept)
    }

    /// Trust the authorities of the file at `path`, in place of any before them.
    ///
    /// # Errors
    /// [`AuthorityError`] when the file has none or cannot be read; what was kept stays.
    pub fn trust_file(&self, path: &str) -> Result<Authorities, AuthorityError> {
        let authorities = Authorities::read(&named_file(&self.beside, path)?)?;
        self.keep(authorities.pem())?;
        Ok(authorities)
    }

    /// Trust only the system's own from now on.
    ///
    /// # Errors
    /// [`AuthorityError`] when that cannot be kept.
    pub fn forget(&self) -> Result<(), AuthorityError> {
        self.keep(String::new())
    }

    fn keep(&self, certificates: String) -> Result<(), AuthorityError> {
        let (storage, dir) = self.beside.place().ok_or(FileError::NoPlace)?;
        settings::write(&**storage, dir, &AuthorityPrefs { certificates })?;
        Ok(())
    }
}

/// What is in the file at the path somebody typed.
pub(crate) fn named_file(settings: &ProxySettings, path: &str) -> Result<Vec<u8>, FileError> {
    let (storage, _) = settings.place().ok_or(FileError::NoPlace)?;
    storage
        .read(&whole_path(path)?)
        .map_err(FileError::Read)?
        .ok_or(FileError::Missing)
}

/// The path somebody typed, with `~` for their home folder.
fn whole_path(typed: &str) -> Result<PathBuf, FileError> {
    let typed = typed.trim();
    let path = match typed.strip_prefix("~/") {
        Some(rest) => std::env::home_dir().ok_or(FileError::NotAPath)?.join(rest),
        None => Path::new(typed).to_path_buf(),
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(FileError::NotAPath)
    }
}
