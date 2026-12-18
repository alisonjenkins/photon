#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]
//! The presence feed names itself in its Debug output. The port it reads from is left out, so
//! the output shows no account detail. No GUI, no homeserver, no network.

use std::sync::Arc;

use elementium_client::fake::FakeClient;
use photon_core::FakePort;
use photon_core::call::presence_feed::ClientPresence;
use photon_core::client_port::ClientPort;

#[test]
fn the_presence_feed_debug_names_the_feed_and_hides_its_port() {
    let port: Arc<dyn ClientPort + Send + Sync> = Arc::new(FakePort::new(FakeClient::new()));
    let feed = ClientPresence::new(port);

    let shown = format!("{feed:?}");

    assert_eq!(shown, "ClientPresence { .. }");
}
