//! Tells the decoder sandbox where its child's program is on Android.
//!
//! An app cannot run itself again as the child, and may only run what the installer unpacked
//! with its native code.

use std::path::Path;

/// Call once the activity is known. Should the phone not say, nothing is decoded: there is no
/// decoding in Photon's own process.
pub fn announce() {
    match crate::phone::native_library_dir() {
        Ok(directory) => {
            photon_decoder::linux::set_program_directory(Path::new(&directory));
        }
        Err(error) => tracing::error!(%error, "no decoder: the app's native folder is unknown"),
    }
}
