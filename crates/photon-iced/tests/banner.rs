//! The sync-lost banner: a line over the window while sync is lost, nothing otherwise.
#![allow(clippy::expect_used)]

use iced_test::simulator;
use photon_iced::banner::BannerArea;

#[test]
fn a_lost_sync_shows_its_line() {
    let mut banner = BannerArea::default();
    banner.show(Some("Can't reach the homeserver. Reconnecting…".to_owned()));
    assert!(
        simulator(banner.view())
            .find("Can't reach the homeserver. Reconnecting…")
            .is_ok()
    );
}

#[test]
fn working_sync_shows_no_banner() {
    let mut banner = BannerArea::default();
    banner.show(Some("Sync stopped: boom. Retrying…".to_owned()));
    banner.show(None);
    assert!(
        simulator(banner.view())
            .find("Sync stopped: boom. Retrying…")
            .is_err()
    );
    assert!(!banner.is_shown());
}
