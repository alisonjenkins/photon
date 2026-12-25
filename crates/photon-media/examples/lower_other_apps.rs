//! Turn other apps down and up again, to hear it work: `cargo run -p photon-media --example
//! lower_other_apps`, with something playing. Down for three seconds, up for three, and down
//! once more until it ends, which must give every app its volume back.

use std::thread::sleep;
use std::time::Duration;

use photon_media::other_apps::DesktopOtherApps;
use photon_platform::other_apps::{OtherApps as _, OthersLevel};

fn main() {
    tracing_subscriber::fmt().init();
    let apps = DesktopOtherApps::default();
    for level in [
        OthersLevel::Lowered(20),
        OthersLevel::Full,
        OthersLevel::Lowered(20),
    ] {
        tracing::info!(?level, "other apps");
        apps.set(level);
        sleep(Duration::from_secs(3));
    }
    drop(apps);
    tracing::info!("done");
}
