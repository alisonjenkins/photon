//! The folders of the spaces rail, kept between launches on this computer.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::rooms::RoomRow;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::FolderId;
use photon_api::space_folders::SpaceFolder;
use serde::Deserialize;
use serde::Serialize;

use crate::Core;
use crate::request_ui_wake;
use crate::settings::Setting;
use crate::settings::SettingsService;

/// A [`SpaceFolder`] as its file holds it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct SavedFolder {
    id: u32,
    name: String,
    spaces: Vec<String>,
    open: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct SavedFolders {
    folders: Vec<SavedFolder>,
}

impl Setting for SavedFolders {
    const KEY: &'static str = "space_folders";
}

/// The folders.
#[derive(Debug)]
pub struct SpaceFoldersShared {
    vm: Observable<Vec<SpaceFolder>>,
    /// Held while a move is with the homeserver.
    moving: Arc<AtomicBool>,
}

/// A move with the homeserver; another may begin once it is dropped.
#[derive(Debug)]
pub struct Moving(Arc<AtomicBool>);

impl Drop for Moving {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl SpaceFoldersShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(Vec::new(), request_ui_wake),
            moving: Arc::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Vec<SpaceFolder>> {
        &self.vm
    }

    /// Begin a move, unless one is going.
    pub fn begin_move(&self) -> Option<Moving> {
        (!self.moving.swap(true, Ordering::AcqRel)).then(|| Moving(Arc::clone(&self.moving)))
    }

    /// Keep the folders in `settings`, and show the ones kept there.
    pub fn use_settings(&self, settings: &SettingsService) {
        settings.keep::<SavedFolders>();
        let kept = settings.value::<SavedFolders>().unwrap_or_default();
        self.vm
            .publish(kept.folders.into_iter().map(read).collect());
    }

    /// Make `change`, and hand back the folders when it made a difference.
    pub fn change(&self, change: FolderChange) -> Option<Vec<SpaceFolder>> {
        let before = self.vm.snapshot();
        let mut folders = before.to_vec();
        apply(&mut folders, change);
        if folders == *before {
            return None;
        }
        self.vm.publish(folders.clone());
        Some(folders)
    }
}

/// The orders to give so that `spaces` come in this order on the rail: only those that change.
/// When each has one already they are dealt out anew, which changes no more than those that
/// moved. Otherwise all get new ones.
pub fn orders(spaces: &[RoomId], rows: &[RoomRow]) -> Vec<(RoomId, String)> {
    let before: Vec<Option<&str>> = spaces
        .iter()
        .map(|space| rows.iter().find(|row| row.id == *space)?.space_order.as_deref())
        .collect();
    let taken: BTreeSet<&str> = before.iter().copied().flatten().collect();
    let dealt: Vec<String> = if taken.len() == spaces.len() {
        taken.into_iter().map(ToOwned::to_owned).collect()
    } else {
        (1..=spaces.len()).map(|nth| format!("{nth:05}")).collect()
    };
    spaces
        .iter()
        .zip(dealt)
        .zip(before)
        .filter(|((_, order), before)| *before != Some(order.as_str()))
        .map(|((space, order), _)| (space.clone(), order))
        .collect()
}

fn apply(folders: &mut Vec<SpaceFolder>, change: FolderChange) {
    match change {
        FolderChange::Add => {
            let last = folders.iter().map(|folder| folder.id.0).max();
            folders.push(SpaceFolder {
                id: FolderId(last.map_or(1, |last| last.saturating_add(1))),
                name: "".into(),
                spaces: Vec::new(),
                open: true,
            });
        }
        FolderChange::Rename(id, name) => {
            if let Some(folder) = find(folders, id) {
                folder.name = name.into();
            }
        }
        FolderChange::Remove(id) => folders.retain(|folder| folder.id != id),
        FolderChange::Put(space, into) => put(folders, space, into),
        FolderChange::SetOpen(id, open) => {
            if let Some(folder) = find(folders, id) {
                folder.open = open;
            }
        }
    }
}

fn put(folders: &mut [SpaceFolder], space: RoomId, into: Option<FolderId>) {
    // A folder that is gone takes nothing, so the space stays where it is.
    if into.is_some_and(|id| find(folders, id).is_none_or(|folder| folder.spaces.contains(&space)))
    {
        return;
    }
    for folder in &mut *folders {
        folder.spaces.retain(|held| *held != space);
    }
    if let Some(folder) = into.and_then(|id| find(folders, id)) {
        folder.spaces.push(space);
    }
}

fn find(folders: &mut [SpaceFolder], id: FolderId) -> Option<&mut SpaceFolder> {
    folders.iter_mut().find(|folder| folder.id == id)
}

fn read(saved: SavedFolder) -> SpaceFolder {
    SpaceFolder {
        id: FolderId(saved.id),
        name: saved.name.into(),
        spaces: saved.spaces.into_iter().map(RoomId::new).collect(),
        open: saved.open,
    }
}

fn saved(folder: &SpaceFolder) -> SavedFolder {
    SavedFolder {
        id: folder.id.0,
        name: folder.name.to_string(),
        spaces: folder.spaces.iter().map(ToString::to_string).collect(),
        open: folder.open,
    }
}

impl<P> Core<P> {
    /// Keep `folders` for the next launch.
    pub(crate) fn keep_folders(&self, folders: &[SpaceFolder]) {
        let folders = folders.iter().map(saved).collect();
        if let Err(error) = self.settings.set(&SavedFolders { folders }) {
            tracing::warn!(%error, "the folders of spaces are not kept for the next launch");
        }
    }
}
