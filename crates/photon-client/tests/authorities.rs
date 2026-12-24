//! A homeserver whose certificate comes from its owner's own authority is reached once that
//! authority is trusted, and not before.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;
mod tls;

use matrix_sdk::config::SyncSettings;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::Authorities;
use photon_client::AuthoritiesError;
use photon_client::CertificateProblem;
use photon_client::Connection;
use photon_client::FindServerError;
use photon_client::FoundServer;
use photon_client::PasswordCredentials;
use photon_client::PasswordSignInError;
use photon_client::SignedIn;
use photon_client::find_server_through;
use photon_client::sign_in_with_password_through;
use photon_platform::fake::FakeSecretStore;
use tls::ServerCertificate;
use tls::TestAuthority;

fn trusting(file: &[u8]) -> Connection {
    Connection {
        authorities: Authorities::read(file).expect("authorities"),
        ..Connection::default()
    }
}

fn pem(authority: &TestAuthority) -> String {
    Authorities::read(&authority.der())
        .expect("an authority")
        .pem()
}

/// A homeserver at `https://localhost:…` with `certificate`.
async fn homeserver(certificate: ServerCertificate) -> (MatrixMockServer, String) {
    let server = homeserver::password_homeserver("token", "DEVICE").await;
    let port = tls::in_front_of(*server.server().address(), certificate).await;
    (server, format!("https://localhost:{port}"))
}

async fn find(
    connection: &Connection,
    certificate: ServerCertificate,
) -> Result<FoundServer, FindServerError> {
    let (_server, address) = homeserver(certificate).await;
    find_server_through(connection, &address).await
}

fn problem(found: Result<FoundServer, FindServerError>) -> Option<CertificateProblem> {
    CertificateProblem::behind(&found.expect_err("not trusted"))
}

#[tokio::test]
async fn sign_in_and_restore_trust_an_added_authority() {
    let authority = TestAuthority::new();
    let (server, address) = homeserver(authority.server(2090)).await;
    let connection = trusting(&authority.der());
    let dir = tempfile::tempdir().expect("tempdir");
    let store = dir.path().join("store");
    let secrets = FakeSecretStore::default();
    let credentials = PasswordCredentials {
        homeserver: &address,
        username: "alice",
        password: "pw",
    };

    let refused = sign_in_with_password_through(
        &Connection::default(),
        &credentials,
        "Photon",
        &secrets,
        &store,
    )
    .await
    .expect_err("the system does not know the authority");
    assert!(matches!(
        refused,
        PasswordSignInError::Client { .. } | PasswordSignInError::Login { .. }
    ));
    assert_eq!(
        CertificateProblem::behind(&refused),
        Some(CertificateProblem::UnknownAuthority)
    );

    let signed_in =
        sign_in_with_password_through(&connection, &credentials, "Photon", &secrets, &store)
            .await
            .expect("sign in");
    let meta = signed_in.session.meta.clone();
    drop(signed_in);
    server.mock_sync().ok(|_| {}).mount().await;
    SignedIn::restore_through(&connection, meta, &secrets, &store)
        .await
        .expect("restore")
        .client
        .sync_once(SyncSettings::default())
        .await
        .expect("sync");
}

#[tokio::test]
async fn what_is_wrong_with_a_certificate_is_told_apart() {
    let authority = TestAuthority::new();
    let trusted = trusting(&authority.der());
    assert!(find(&trusted, authority.server(2090)).await.is_ok());

    let other = TestAuthority::new();
    for (certificate, wrong) in [
        // Another authority of the same name, as after its owner made it anew.
        (other.server(2090), CertificateProblem::UnknownAuthority),
        (authority.server(2001), CertificateProblem::Expired),
    ] {
        assert_eq!(problem(find(&trusted, certificate).await), Some(wrong));
    }

    let (_server, address) = homeserver(authority.server(2090)).await;
    let elsewhere = address.replace("localhost", "127.0.0.1");
    assert_eq!(
        problem(find_server_through(&trusted, &elsewhere).await),
        Some(CertificateProblem::OtherName)
    );
}

#[tokio::test]
async fn a_server_that_signed_its_own_certificate_can_be_trusted_by_it() {
    let certificate = tls::self_signed_server(false);
    let trusted = trusting(&certificate.der);
    assert!(find(&trusted, certificate).await.is_ok());

    // `openssl req -x509` makes it an authority as well, which no server may be.
    let certificate = tls::self_signed_server(true);
    let trusted = trusting(&certificate.der);
    assert_eq!(
        problem(find(&trusted, certificate).await),
        Some(CertificateProblem::AuthoritysOwn)
    );
}

#[tokio::test]
async fn a_server_that_is_not_there_has_no_certificate_problem() {
    let found = find_server_through(&Connection::default(), "https://localhost:1").await;
    assert_eq!(problem(found), None);
}

#[test]
fn an_authority_is_shown_as_its_owner_can_check_it() {
    let authority = TestAuthority::new();
    let read = Authorities::read(&authority.der()).expect("authorities");
    let list = read.list();
    assert_eq!(list.len(), 1);
    let shown = list.first().expect("one certificate was read");
    assert_eq!(shown.name, tls::NAME);
    let until = shown.valid_until.expect("a date").to_string();
    assert!(until.starts_with("2090-01-01"), "{until}");
    assert_eq!(shown.fingerprint.len(), 95);
    assert_eq!(Authorities::read(read.pem().as_bytes()), Ok(read));
}

#[test]
fn a_file_may_hold_several_certificates_and_other_things_which_are_left_behind() {
    let (one, two) = (TestAuthority::new(), TestAuthority::new());
    let key = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
    let file = format!("Certificate:\n  notes\n{}{key}{}", pem(&one), pem(&two));
    let read = Authorities::read(file.as_bytes()).expect("authorities");
    assert_eq!(read.der(), [one.der(), two.der()]);
    assert!(!read.pem().contains("PRIVATE"));

    assert_eq!(
        Authorities::read(key.as_bytes()),
        Err(AuthoritiesError::None)
    );
}

#[test]
fn a_file_without_a_usable_certificate_is_refused() {
    let broken = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
    for (file, error) in [
        ("", AuthoritiesError::None),
        ("hello", AuthoritiesError::None),
        (broken, AuthoritiesError::Unreadable),
    ] {
        assert_eq!(Authorities::read(file.as_bytes()), Err(error), "{file}");
    }
}
