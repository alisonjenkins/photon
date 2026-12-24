//! A homeserver that lets in only those with a certificate of their own lets Photon in with one.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;
mod tls;

use photon_client::Authorities;
use photon_client::CertificateProblem;
use photon_client::Connection;
use photon_client::OwnCertificate;
use photon_client::OwnCertificateError;
use photon_client::find_server_through;
use tls::TestAuthority;

#[tokio::test]
async fn a_server_for_members_lets_in_only_who_shows_a_certificate_it_knows() {
    let authority = TestAuthority::new();
    let server = homeserver::password_homeserver("token", "DEVICE").await;
    let port = tls::in_front_of_members(
        *server.server().address(),
        authority.server(2090),
        &authority,
    )
    .await;
    let address = format!("https://localhost:{port}");
    let showing = |own: Option<String>| Connection {
        authorities: Authorities::read(&authority.der()).expect("authorities"),
        own_certificate: own.map(|own| OwnCertificate::read(own.as_bytes()).expect("a pair")),
        ..Connection::default()
    };

    let mine = showing(Some(authority.server(2090).pem()));
    find_server_through(&mine, &address).await.expect("let in");

    let stranger = TestAuthority::new().server(2090).pem();
    for (own, problem) in [
        (None, CertificateProblem::WantsOurs),
        (Some(stranger), CertificateProblem::RefusedOurs),
    ] {
        let error = find_server_through(&showing(own), &address)
            .await
            .expect_err("turned away");
        assert_eq!(
            CertificateProblem::behind(&error),
            Some(problem),
            "{error:?}"
        );
    }
}

#[test]
fn the_kept_text_reads_back_and_only_it_holds_the_key() {
    let file = TestAuthority::new().server(2090).pem();
    let own = OwnCertificate::read(file.as_bytes()).expect("a pair");
    let kept = own.secret_text();
    assert_eq!(OwnCertificate::read(kept.as_bytes()), Ok(own.clone()));

    assert!(kept.contains("PRIVATE KEY"));
    let (_, key) = file.split_once("BEGIN PRIVATE KEY-----\n").expect("a key");
    let secret = key.lines().next().expect("a key");
    assert!(!format!("{own:?} {}", own.chain().pem()).contains(secret));
}

#[test]
fn what_a_file_lacks_is_said() {
    let (one, two) = (
        TestAuthority::new().server(2090).pem(),
        TestAuthority::new().server(2090).pem(),
    );
    let (certificate, _) = one.split_once("-----BEGIN PRIVATE").expect("a key");
    let (_, key) = two.split_once("-----BEGIN PRIVATE").expect("a key");
    let locked = one.replace("PRIVATE KEY", "ENCRYPTED PRIVATE KEY");
    for (file, error) in [
        ("hello".to_owned(), OwnCertificateError::NoCertificate),
        (certificate.to_owned(), OwnCertificateError::NoKey),
        (locked, OwnCertificateError::LockedKey),
        (
            format!("{certificate}-----BEGIN PRIVATE{key}"),
            OwnCertificateError::OtherKey,
        ),
    ] {
        assert_eq!(OwnCertificate::read(file.as_bytes()), Err(error));
    }
}
