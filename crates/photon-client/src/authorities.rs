//! Certificate authorities trusted beside the ones the system trusts, for a homeserver whose
//! certificate comes from its owner's own authority.

use jiff::Timestamp;
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use sha2::Digest;
use sha2::Sha256;
use x509_cert::Certificate;
use x509_cert::der::Decode;
use x509_cert::der::EncodePem;
use x509_cert::der::pem::LineEnding;
use x509_cert::name::Name;

/// The certificates of some authorities. By default none, which leaves the system's alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Authorities {
    certificates: Vec<Vec<u8>>,
}

/// One authority, as a person can check it against what its owner says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authority {
    pub name: String,
    pub valid_until: Option<Timestamp>,
    /// The SHA-256 of the certificate, in pairs of hexadecimal digits.
    pub fingerprint: String,
}

/// Why a file is not one of authorities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AuthoritiesError {
    #[error("the file holds no certificate")]
    None,
    #[error("the file holds a certificate that cannot be read")]
    Unreadable,
}

impl Authorities {
    /// Read the certificates of a file: any number as PEM text, or one as DER. Whatever else
    /// a PEM file holds, such as a private key, is left behind.
    ///
    /// # Errors
    /// [`AuthoritiesError`] when there is none, or one that no connection could use.
    pub fn read(file: &[u8]) -> Result<Self, AuthoritiesError> {
        const PEM: &[u8] = b"-----BEGIN ";
        let certificates = if file.windows(PEM.len()).any(|part| part == PEM) {
            CertificateDer::pem_slice_iter(file)
                .map(|found| found.map(|certificate| certificate.to_vec()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| AuthoritiesError::Unreadable)?
        } else if Certificate::from_der(file).is_ok() {
            vec![file.to_vec()]
        } else {
            Vec::new()
        };
        if certificates.is_empty() {
            return Err(AuthoritiesError::None);
        }
        let usable = certificates.iter().all(|certificate| {
            Certificate::from_der(certificate).is_ok() && is_anchor(certificate)
        });
        if usable {
            Ok(Self { certificates })
        } else {
            Err(AuthoritiesError::Unreadable)
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.certificates.is_empty()
    }

    /// Each certificate's DER bytes.
    #[must_use]
    pub fn der(&self) -> &[Vec<u8>] {
        &self.certificates
    }

    /// The certificates as one text, which [`Self::read`] reads back.
    #[must_use]
    pub fn pem(&self) -> String {
        self.decoded()
            .filter_map(|certificate| certificate.to_pem(LineEnding::LF).ok())
            .collect()
    }

    #[must_use]
    pub fn list(&self) -> Vec<Authority> {
        self.decoded()
            .zip(&self.certificates)
            .map(|(certificate, der)| {
                let certificate = certificate.tbs_certificate();
                let until = certificate.validity().not_after.to_unix_duration();
                Authority {
                    name: name_of(certificate.subject()),
                    valid_until: i64::try_from(until.as_secs())
                        .ok()
                        .and_then(|second| Timestamp::from_second(second).ok()),
                    fingerprint: fingerprint(der),
                }
            })
            .collect()
    }

    /// Every certificate was decoded once by [`Self::read`], so none is left out.
    fn decoded(&self) -> impl Iterator<Item = Certificate> + '_ {
        self.certificates
            .iter()
            .filter_map(|certificate| Certificate::from_der(certificate).ok())
    }
}

/// Whether the TLS library takes `certificate`: one it does not take would fail every
/// connection, to any server.
#[cfg(not(target_arch = "wasm32"))]
fn is_anchor(certificate: &[u8]) -> bool {
    rustls::RootCertStore::empty()
        .add(CertificateDer::from(certificate))
        .is_ok()
}

/// A page in a browser makes no TLS connection of its own.
#[cfg(target_arch = "wasm32")]
const fn is_anchor(_certificate: &[u8]) -> bool {
    true
}

fn name_of(subject: &Name) -> String {
    let short = [subject.common_name(), subject.organization()]
        .into_iter()
        .find_map(|name| name.ok().flatten())
        .map(|name| name.value().into_owned());
    let name: String = short
        .unwrap_or_else(|| subject.to_string())
        .chars()
        .filter(|letter| !letter.is_control())
        .collect();
    if name.is_empty() {
        "an authority without a name".to_owned()
    } else {
        name
    }
}

fn fingerprint(certificate: &[u8]) -> String {
    Sha256::digest(certificate)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}
