//! The certificate a person shows to a homeserver that lets in only those who have one.

use std::fmt;

#[cfg(not(target_arch = "wasm32"))]
use rustls_pki_types::CertificateDer;
use rustls_pki_types::PrivateKeyDer;
use rustls_pki_types::pem::PemObject;
use zeroize::Zeroizing;

use crate::Authorities;

/// A certificate and the private key to it. `Debug` leaves the key out.
#[derive(Clone, PartialEq, Eq)]
pub struct OwnCertificate {
    /// The certificate itself first, then any that vouch for it.
    chain: Authorities,
    /// The key's own PEM text, as the file had it.
    key: Zeroizing<String>,
}

impl fmt::Debug for OwnCertificate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnCertificate")
            .field("chain", &self.chain.list())
            .finish_non_exhaustive()
    }
}

/// Why a file is not a certificate with its key. Never quotes the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OwnCertificateError {
    #[error("the file holds no certificate that can be read")]
    NoCertificate,
    #[error("the file holds no private key; it needs the certificate and its key, as PEM text")]
    NoKey,
    #[error("the private key is locked with a password; save it without one first")]
    LockedKey,
    #[error("the private key does not belong to the certificate")]
    OtherKey,
}

impl OwnCertificate {
    /// Read a PEM file with a certificate, its private key and any certificates that vouch for it.
    ///
    /// # Errors
    /// [`OwnCertificateError`] when a part is missing or the two do not belong together.
    pub fn read(file: &[u8]) -> Result<Self, OwnCertificateError> {
        let chain = Authorities::read(file).map_err(|_| OwnCertificateError::NoCertificate)?;
        let text = Zeroizing::new(String::from_utf8_lossy(file).into_owned());
        let key = key_text(&text)?;
        let certificate = Self { chain, key };
        if certificate.belongs_together() {
            Ok(certificate)
        } else {
            Err(OwnCertificateError::OtherKey)
        }
    }

    /// The certificates, which hold no secret.
    #[must_use]
    pub const fn chain(&self) -> &Authorities {
        &self.chain
    }

    /// Everything, private key included, as [`Self::read`] reads it back. Only for a secret store.
    #[must_use]
    pub fn secret_text(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("{}{}", self.chain.pem(), self.key.as_str()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn belongs_together(&self) -> bool {
        let Ok(key) = PrivateKeyDer::from_pem_slice(self.key.as_bytes()) else {
            return false;
        };
        let chain = self
            .chain
            .der()
            .iter()
            .map(|certificate| CertificateDer::from(certificate.clone()))
            .collect();
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        rustls::sign::CertifiedKey::from_der(chain, key, &provider).is_ok()
    }

    /// A page in a browser makes no TLS connection of its own.
    #[cfg(target_arch = "wasm32")]
    fn belongs_together(&self) -> bool {
        PrivateKeyDer::from_pem_slice(self.key.as_bytes()).is_ok()
    }
}

/// The private key's part of `text`, a PEM file.
fn key_text(text: &str) -> Result<Zeroizing<String>, OwnCertificateError> {
    // Both kinds of locked key: PKCS#8's own label, and OpenSSL's old header.
    if text.contains("BEGIN ENCRYPTED PRIVATE KEY") || text.contains("Proc-Type: 4,ENCRYPTED") {
        return Err(OwnCertificateError::LockedKey);
    }
    ["PRIVATE KEY", "EC PRIVATE KEY", "RSA PRIVATE KEY"]
        .into_iter()
        .find_map(|label| {
            let end = format!("-----END {label}-----");
            let (_, rest) = text.split_once(&format!("-----BEGIN {label}-----"))?;
            let (body, _) = rest.split_once(&end)?;
            Some(Zeroizing::new(format!(
                "-----BEGIN {label}-----{body}{end}\n"
            )))
        })
        .ok_or(OwnCertificateError::NoKey)
}
