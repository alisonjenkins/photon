//! A certificate authority made for a test, and a server behind TLS with its certificates.

#![allow(dead_code, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;

use base64::Engine;
use rcgen::BasicConstraints;
use rcgen::CertificateParams;
use rcgen::CertifiedIssuer;
use rcgen::DnType;
use rcgen::IsCa;
use rcgen::KeyPair;
use tokio::io::copy_bidirectional;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::RootCertStore;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::pki_types::CertificateDer;
use tokio_rustls::rustls::pki_types::PrivateKeyDer;
use tokio_rustls::rustls::server::WebPkiClientVerifier;
use tokio_rustls::rustls::server::danger::ClientCertVerifier;

pub const NAME: &str = "Home Lab CA";

pub struct TestAuthority(CertifiedIssuer<'static, KeyPair>);

/// A server's certificate and the key to it.
pub struct ServerCertificate {
    pub der: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

impl ServerCertificate {
    /// The certificate and its key as one PEM file.
    pub fn pem(&self) -> String {
        let part = |label: &str, der: &[u8]| {
            let text = base64::engine::general_purpose::STANDARD.encode(der);
            format!("-----BEGIN {label}-----\n{text}\n-----END {label}-----\n")
        };
        let key = part("PRIVATE KEY", self.key.secret_der());
        format!("{}{key}", part("CERTIFICATE", &self.der))
    }
}

fn params(name: &str, year: i32) -> CertificateParams {
    let mut params = CertificateParams::new(vec!["localhost".to_owned()]).expect("a name");
    params.distinguished_name.push(DnType::CommonName, name);
    params.not_after = rcgen::date_time_ymd(year, 1, 1);
    params
}

fn self_signed(params: &CertificateParams) -> ServerCertificate {
    let key = KeyPair::generate().expect("a key");
    let der = params.self_signed(&key).expect("a certificate").into();
    ServerCertificate {
        der,
        key: PrivateKeyDer::try_from(key.serialize_der()).expect("a key"),
    }
}

impl TestAuthority {
    pub fn new() -> Self {
        let mut params = params(NAME, 2090);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().expect("a key");
        Self(CertifiedIssuer::self_signed(params, key).expect("an authority"))
    }

    pub fn der(&self) -> Vec<u8> {
        self.0.der().to_vec()
    }

    /// A certificate for `localhost`, which ends with `year`.
    pub fn server(&self, year: i32) -> ServerCertificate {
        let key = KeyPair::generate().expect("a key");
        let certificate = params("localhost", year)
            .signed_by(&key, &self.0)
            .expect("a certificate");
        ServerCertificate {
            der: certificate.into(),
            key: PrivateKeyDer::try_from(key.serialize_der()).expect("a key"),
        }
    }
}

/// A server's certificate that no authority signed. With `ca` it says it is an authority too,
/// as `openssl req -x509` makes it.
pub fn self_signed_server(ca: bool) -> ServerCertificate {
    let mut params = params("localhost", 2090);
    if ca {
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    }
    self_signed(&params)
}

/// Serve `behind` as [`in_front_of`] does, to those with a certificate from `members` alone.
pub async fn in_front_of_members(
    behind: SocketAddr,
    certificate: ServerCertificate,
    members: &TestAuthority,
) -> u16 {
    let mut roots = RootCertStore::empty();
    roots.add(members.0.der().clone()).expect("an authority");
    let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
        .build()
        .expect("a verifier");
    serve(behind, certificate, verifier).await
}

/// Serve `behind`, which speaks plain HTTP, over TLS on another port, as a reverse proxy does.
/// Returns that port.
pub async fn in_front_of(behind: SocketAddr, certificate: ServerCertificate) -> u16 {
    serve(behind, certificate, WebPkiClientVerifier::no_client_auth()).await
}

async fn serve(
    behind: SocketAddr,
    certificate: ServerCertificate,
    members: Arc<dyn ClientCertVerifier>,
) -> u16 {
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("versions")
    .with_client_cert_verifier(members)
    .with_single_cert(vec![certificate.der], certificate.key)
    .expect("a server");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("address").port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                // A client that does not trust the certificate hangs up here.
                let Ok(mut stream) = acceptor.accept(stream).await else {
                    return;
                };
                let mut server = TcpStream::connect(behind).await.expect("the server behind");
                let _ = copy_bidirectional(&mut stream, &mut server).await;
            });
        }
    });
    port
}
