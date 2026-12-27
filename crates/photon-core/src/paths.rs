//! Where a frontend keeps the client's store and the signed-in account's metadata. Every GUI
//! and the headless bin use these, so each opens the same account on one device.

use std::path::{Path, PathBuf};

use photon_types::product::DATA_DIR_NAME;

/// The client's local store under the data directory `data_dir`.
#[must_use]
pub fn store_location_in(data_dir: &Path) -> PathBuf {
    data_dir.join(DATA_DIR_NAME).join("store")
}

/// The signed-in account's metadata file under the data directory `data_dir`.
#[must_use]
pub fn session_meta_path_in(data_dir: &Path) -> PathBuf {
    data_dir.join(DATA_DIR_NAME).join("session.json")
}

/// The folder of a site that holds the page tried beside the one everybody uses.
pub const TRIAL_FOLDER: &str = "next";

/// What a page's stores are named after, from its address' `path`.
///
/// A browser keeps one set of stores for a whole site. Two pages of one site would open the same
/// account at once, which breaks its encryption, so the page in [`TRIAL_FOLDER`] has its own.
#[must_use]
pub fn page_data_name(path: &str) -> String {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    if folder.rsplit('/').next() == Some(TRIAL_FOLDER) {
        format!("{DATA_DIR_NAME}-{TRIAL_FOLDER}")
    } else {
        DATA_DIR_NAME.to_owned()
    }
}

/// What this page's stores are named after.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn data_name() -> String {
    let path = web_sys::window().and_then(|window| window.location().pathname().ok());
    page_data_name(&path.unwrap_or_default())
}

/// Where the client keeps its local store, or `None` where the target gives no data directory.
#[must_use]
pub fn default_store_location() -> Option<photon_client::StoreLocation> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        dirs::data_dir().map(|dir| store_location_in(&dir))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Some(data_name())
    }
}

/// Where the signed-in account's non-secret metadata is kept: a file natively, a
/// `localStorage` key of the same name in the browser.
#[must_use]
pub fn default_session_meta_path() -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        dirs::data_dir().map(|dir| session_meta_path_in(&dir))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Some(PathBuf::from(format!("{}/session.json", data_name())))
    }
}

/// Where the settings pages' choices are kept, one file each, beside the session file.
#[must_use]
pub fn default_settings_dir() -> Option<PathBuf> {
    default_session_meta_path().and_then(|path| path.parent().map(Path::to_path_buf))
}

/// Where the emoji last reacted with from the picker are kept, beside the session file.
#[must_use]
pub fn default_recent_emoji_path() -> Option<PathBuf> {
    default_session_meta_path().map(|path| path.with_file_name("recent_emoji.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // expect: a host with no data dir fails here by design, and the test says so.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_native_defaults_sit_under_the_product_folder_of_the_host_data_dir() {
        let store = default_store_location().expect("a data folder on this host");
        assert!(
            store.ends_with(Path::new(DATA_DIR_NAME).join("store")),
            "the store is in the product folder: {store:?}"
        );
        let meta = default_session_meta_path().expect("a data folder on this host");
        assert!(
            meta.ends_with(Path::new(DATA_DIR_NAME).join("session.json")),
            "the session file is in the product folder: {meta:?}"
        );
        let recent = default_recent_emoji_path().expect("a data folder on this host");
        assert!(
            recent.ends_with(Path::new(DATA_DIR_NAME).join("recent_emoji.json")),
            "the recent emoji file is in the product folder: {recent:?}"
        );
    }

    #[test]
    fn the_page_tried_beside_the_other_has_stores_of_its_own() {
        for usual in ["/", "/photon/", "/photon/index.html", "", "/next.html", "/next/photon/"] {
            assert_eq!(page_data_name(usual), DATA_DIR_NAME, "{usual}");
        }
        for trial in ["/photon/next/", "/photon/next/index.html", "/next/"] {
            assert_eq!(page_data_name(trial), format!("{DATA_DIR_NAME}-next"), "{trial}");
        }
    }

    #[test]
    fn the_store_and_the_session_file_sit_in_the_product_folder() {
        let data = Path::new("/data");

        assert_eq!(
            store_location_in(data),
            data.join(DATA_DIR_NAME).join("store")
        );
        assert_eq!(
            session_meta_path_in(data),
            data.join(DATA_DIR_NAME).join("session.json")
        );
    }
}
