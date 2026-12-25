//! How every request to the homeserver is made: the way there, and whose certificates count.

use crate::Authorities;
use crate::OwnCertificate;
use crate::ProxyChoice;

/// How the homeserver is reached. By default as the system says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Connection {
    pub proxy: ProxyChoice,
    /// Trusted beside the system's own.
    pub authorities: Authorities,
    /// Shown to a server that asks who connects.
    pub own_certificate: Option<OwnCertificate>,
}

impl From<ProxyChoice> for Connection {
    fn from(proxy: ProxyChoice) -> Self {
        Self {
            proxy,
            ..Self::default()
        }
    }
}

/// What a server's certificate, or its wish for one of ours, stopped, for the person signing in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CertificateProblem {
    #[error(
        "its certificate comes from an authority this computer does not know. If the server is \
         your own, add its authority in Settings, then Network"
    )]
    UnknownAuthority,
    #[error("its certificate has expired")]
    Expired,
    #[error("its certificate is not valid yet. Check this computer's clock")]
    NotYet,
    #[error("its certificate is for another name")]
    OtherName,
    #[error(
        "its certificate is an authority's own, which cannot also be a server's. The server \
         needs one signed by that authority"
    )]
    AuthoritysOwn,
    #[error("its certificate is not valid")]
    Invalid,
    #[error(
        "it lets in only those who show a certificate of their own. Add yours in Settings, then \
         Network"
    )]
    WantsOurs,
    #[error("it did not accept your certificate")]
    RefusedOurs,
}

impl CertificateProblem {
    /// The problem behind `error`, when a server's certificate was why a request failed.
    #[must_use]
    pub fn behind(error: &(dyn std::error::Error + 'static)) -> Option<Self> {
        let mut next = Some(error);
        while let Some(error) = next {
            if let Some(found) = found(error) {
                return Some(found);
            }
            // An I/O error's `source` skips the error it was made from.
            next = error.downcast_ref::<std::io::Error>().map_or_else(
                || error.source(),
                |outer| {
                    let inner: &(dyn std::error::Error + 'static) = outer.get_ref()?;
                    Some(inner)
                },
            );
        }
        None
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn found(error: &(dyn std::error::Error + 'static)) -> Option<CertificateProblem> {
    use rustls::AlertDescription;
    use rustls::CertificateError;
    use rustls::Error;

    let problem = match error.downcast_ref::<Error>()? {
        Error::InvalidCertificate(problem) => problem,
        Error::AlertReceived(AlertDescription::CertificateRequired) => {
            return Some(CertificateProblem::WantsOurs);
        }
        Error::AlertReceived(
            AlertDescription::AccessDenied
            | AlertDescription::BadCertificate
            | AlertDescription::CertificateExpired
            | AlertDescription::CertificateRevoked
            | AlertDescription::CertificateUnknown
            | AlertDescription::DecryptError
            | AlertDescription::UnknownCA
            | AlertDescription::UnsupportedCertificate,
        ) => return Some(CertificateProblem::RefusedOurs),
        _ => return None,
    };
    Some(match problem {
        // A bad signature is one by another key than that of the known authority of this name.
        CertificateError::UnknownIssuer | CertificateError::BadSignature => {
            CertificateProblem::UnknownAuthority
        }
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
            CertificateProblem::Expired
        }
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            CertificateProblem::NotYet
        }
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            CertificateProblem::OtherName
        }
        CertificateError::Other(other)
            if matches!(
                other.0.downcast_ref::<webpki::Error>(),
                Some(webpki::Error::CaUsedAsEndEntity)
            ) =>
        {
            CertificateProblem::AuthoritysOwn
        }
        _ => CertificateProblem::Invalid,
    })
}

/// A browser does not say why a request failed.
#[cfg(target_arch = "wasm32")]
fn found(_error: &(dyn std::error::Error + 'static)) -> Option<CertificateProblem> {
    None
}
