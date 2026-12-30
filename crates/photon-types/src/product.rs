//! The product name, spelled once.
//!
//! Window titles, the `OpenXR` application name, the desktop file, the user agent and storage
//! paths read these. Crate names stay as they are.

/// Name shown to people.
pub const DISPLAY_NAME: &str = "Photon";

/// What a new session is called in the account's session list, until its owner renames it. It says
/// which kind of computer it is on and no more: the people in one's rooms can read it.
pub const SESSION_NAME: &str = if cfg!(target_arch = "wasm32") {
    "Photon in a browser"
} else if cfg!(target_os = "linux") {
    "Photon on Linux"
} else if cfg!(target_os = "windows") {
    "Photon on Windows"
} else if cfg!(target_os = "macos") {
    "Photon on macOS"
} else if cfg!(target_os = "freebsd") {
    "Photon on FreeBSD"
} else if cfg!(target_os = "openbsd") {
    "Photon on OpenBSD"
} else if cfg!(target_os = "android") {
    "Photon on Android"
} else if cfg!(target_os = "ios") {
    "Photon on iOS"
} else {
    DISPLAY_NAME
};

/// Reverse-DNS application id.
pub const APP_ID: &str = "com.alisonjenkins.photon";

/// The name of something this client adds to Matrix, as a constant.
///
/// `extension_name!("x")` is `com.alisonjenkins.photon.x`. Names made at run time come from
/// `photon_matrixrtc::namespace::extension_name`; nothing else spells the prefix.
#[macro_export]
macro_rules! extension_name {
    ($suffix:literal) => {
        concat!("com.alisonjenkins.photon.", $suffix)
    };
}

/// Directory name under the platform's data directory.
pub const DATA_DIR_NAME: &str = APP_ID;

/// Service name under which secrets are stored in the keyring.
pub const KEYRING_SERVICE: &str = APP_ID;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_named_after_the_product_and_where_it_runs() {
        let place = SESSION_NAME.strip_prefix(DISPLAY_NAME);
        assert!(place.is_some_and(|place| place.len() > 1), "{SESSION_NAME}");
    }
}
