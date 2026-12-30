//! The other apps of the desktop, for the core to turn down while people speak.

use std::sync::Arc;

use photon_platform::other_apps::OtherApps;

use crate::devices::synthetic_requested;

/// The desktop's other apps, or `None` with synthetic media on: a test run leaves them alone.
/// Always `None` off Linux, where nothing reaches them yet.
#[must_use]
pub fn os_other_apps() -> Option<Arc<dyn OtherApps>> {
    if synthetic_requested() {
        return None;
    }
    #[cfg(target_os = "linux")]
    return Some(Arc::new(photon_media::other_apps::DesktopOtherApps::default()));
    #[cfg(not(target_os = "linux"))]
    None
}
