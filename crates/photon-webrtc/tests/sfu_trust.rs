//! A media server whose certificate comes from its owner's own authority is connected to once
//! that authority is trusted, and not before.
#![allow(clippy::expect_used, clippy::panic)]

#[path = "../../photon-client/tests/tls/mod.rs"]
mod tls;

use photon_webrtc::livekit::SfuTrust;
use photon_webrtc::livekit::SignalClient;
use photon_webrtc::livekit::SignalError;
use tls::TestAuthority;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Error as WsError;

/// A server that turns every request down, so an answer from it proves TLS was set up.
async fn refusing_server(authority: &TestAuthority) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let behind = listener.local_addr().expect("address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let answer = b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n";
            let _ = stream.write_all(answer).await;
            // Kept open: closing now could take the answer back.
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut stream, &mut tokio::io::sink()).await;
            });
        }
    });
    let port = tls::in_front_of(behind, authority.server(2090)).await;
    format!("https://localhost:{port}")
}

async fn refused(url: &str, trust: &SfuTrust) -> WsError {
    match SignalClient::connect(url, "token", trust).await {
        Err(SignalError::Handshake(error)) => *error,
        Err(error) => panic!("{error:?}"),
        Ok(_) => panic!("the server turns every request down"),
    }
}

#[tokio::test]
async fn an_added_authority_is_trusted_and_no_other() {
    let authority = TestAuthority::new();
    let url = refusing_server(&authority).await;
    let trusted = SfuTrust::with(&[authority.der()]).expect("trust");
    let error = refused(&url, &trusted).await;
    assert!(matches!(error, WsError::Http(_)), "{error:?}");

    let other = SfuTrust::with(&[TestAuthority::new().der()]).expect("trust");
    for trust in [SfuTrust::default(), other] {
        let error = refused(&url, &trust).await;
        assert!(matches!(error, WsError::Io(_)), "{error:?}");
    }
}

#[test]
fn a_certificate_that_does_not_read_is_an_error() {
    assert!(SfuTrust::with(&[b"hello".to_vec()]).is_err());
}
