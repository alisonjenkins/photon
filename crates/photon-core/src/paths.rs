//! Where a frontend keeps the client's store and the signed-in account's metadata. Every GUI
//! and the headless bin use these, so each opens the same account on one device.

use std::path::{Path, PathBuf};

use elementium_types::product::DATA_DIR_NAME;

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

/// Where the client keeps its local store, or `None` where the target gives no data directory.
#[must_use]
pub fn default_store_location() -> Option<elementium_client::StoreLocation> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        dirs::data_dir().map(|dir| store_location_in(&dir))
    }
    #[cfg(target_arch = "wasm32")]
    {
        Some(DATA_DIR_NAME.to_owned())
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
        Some(PathBuf::from(format!("{DATA_DIR_NAME}/session.json")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
