//! [`SpaceFoldersApi`](photon_api) for [`Core`].

use photon_api::Observable;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::SpaceFolder;
use photon_api::space_folders::SpaceFoldersApi;

use crate::Core;

impl<P> SpaceFoldersApi for Core<P> {
    fn space_folders(&self) -> &Observable<Vec<SpaceFolder>> {
        self.space_folders.vm()
    }

    fn change_space_folders(&self, change: FolderChange) {
        if let Some(folders) = self.space_folders.change(change) {
            self.keep_folders(&folders);
        }
    }
}
