//! Whose certificates count when connecting to an SFU.

use std::sync::Arc;

use rustls::ClientConfig;
use rustls::RootCertStore;
use rustls::pki_types::CertificateDer;
use tokio_tungstenite::Connector;

/// The authorities an SFU's certificate may come from. By default the system's own.
#[derive(Clone, Debug, Default)]
pub struct SfuTrust(Option<Arc<ClientConfig>>);

impl SfuTrust {
    /// The system's own authorities and `added`, the DER bytes of others' certificates.
    ///
    /// # Errors
    /// The TLS library's, when it does not take one of `added`.
    pub fn with(added: &[Vec<u8>]) -> Result<Self, rustls::Error> {
        if added.is_empty() {
            return Ok(Self::default());
        }
        Ok(Self(Some(Arc::new(client_config(added)?))))
    }

    /// What the WebSocket library connects with; `None` is its own way, the system's.
    pub(super) fn connector(&self) -> Option<Connector> {
        self.0.clone().map(Connector::Rustls)
    }

    /// What any other connection over TLS is opened with.
    pub(crate) fn tls(&self) -> Result<Arc<ClientConfig>, rustls::Error> {
        self.0
            .clone()
            .map_or_else(|| client_config(&[]).map(Arc::new), Ok)
    }
}

/// A client that trusts the system's own authorities and `added`.
fn client_config(added: &[Vec<u8>]) -> Result<ClientConfig, rustls::Error> {
    let mut roots = RootCertStore::empty();
    for certificate in added {
        roots.add(CertificateDer::from(certificate.as_slice()))?;
    }
    let system = rustls_native_certs::load_native_certs();
    for error in &system.errors {
        tracing::warn!(%error, "one of the system's certificate authorities did not load");
    }
    roots.add_parsable_certificates(system.certs);
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth())
}
