//! How many connections the WHIP endpoint holds at once.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test may panic on bad setup"
)]

use std::sync::Arc;

use photon_webrtc::whip::WhipToken;
use photon_webrtc::whip::http::{Answer, MAX_CONNECTIONS, OfferRefusal, WhipSessions, bind, serve};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

struct NoSessions;

impl WhipSessions for NoSessions {
    fn offer(&self, _sdp: &str) -> Result<Answer, OfferRefusal> {
        Err(OfferRefusal::Busy)
    }

    fn delete(&self, _id: &str) -> bool {
        false
    }
}

async fn ask(mut stream: TcpStream) -> String {
    let _ = stream.write_all(b"OPTIONS /whip HTTP/1.1\r\n\r\n").await;
    let mut answer = Vec::new();
    // A connection closed unanswered may also be reset.
    let _ = stream.read_to_end(&mut answer).await;
    String::from_utf8_lossy(&answer).into_owned()
}

#[tokio::test]
async fn silent_connections_do_not_pile_up() {
    let listener = bind(0).await.unwrap().remove(0);
    let address = listener.local_addr().unwrap();
    let token = Arc::new(WhipToken::from_secret("s3cret".to_owned()));
    let endpoint = tokio::spawn(serve(listener, token, Arc::new(NoSessions)));

    let mut silent = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        silent.push(TcpStream::connect(address).await.unwrap());
    }
    let above = ask(TcpStream::connect(address).await.unwrap()).await;
    assert_eq!(above, "", "a connection above the limit is closed");

    let first = ask(silent.remove(0)).await;
    assert!(
        first.starts_with("HTTP/1.1 204"),
        "one held is answered: {first}"
    );
    let next = ask(TcpStream::connect(address).await.unwrap()).await;
    assert!(
        next.starts_with("HTTP/1.1 204"),
        "a place that comes free is used: {next}"
    );
    endpoint.abort();
}
