//! Folders of spaces (backlog B98), over the fake client.
#![cfg(feature = "fake")]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::rooms::RoomsApi;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::FolderId;
use photon_api::space_folders::SpaceFoldersApi;
use photon_client::RoomKind;
use photon_client::RoomSummary;
use photon_core::FakeCore;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsService;
use photon_core::settings::SettingsStorage;
use support::block_on;
use support::fake_client;
use support::room_summary;
use support::signed_in_core;

const ONE: FolderId = FolderId(1);
const TWO: FolderId = FolderId(2);

fn launch(kept: &Arc<dyn SettingsStorage>) -> FakeCore {
    let settings = SettingsService::new(Arc::clone(kept), Some("/kept".into()), || {});
    let (core, _) = photon_core::Core::new(photon_core::FakePort::new(fake_client()));
    core.with_settings(settings)
}

fn fresh() -> FakeCore {
    let kept: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    launch(&kept)
}

/// Each folder's number, title and spaces.
fn told(core: &FakeCore) -> Vec<String> {
    let folders = core.space_folders().snapshot();
    folders
        .iter()
        .map(|folder| {
            let held: Vec<_> = folder.spaces.iter().map(ToString::to_string).collect();
            format!("{} {} {}", folder.id.0, folder.title(), held.join(","))
        })
        .collect()
}

fn put(core: &FakeCore, space: &str, into: Option<FolderId>) {
    core.change_space_folders(FolderChange::Put(RoomId::new(space), into));
}

#[test]
fn a_space_is_in_one_folder_at_a_time() {
    let core = fresh();
    core.change_space_folders(FolderChange::Add);
    core.change_space_folders(FolderChange::Add);
    core.change_space_folders(FolderChange::Rename(ONE, "Work".to_owned()));
    put(&core, "!a", Some(ONE));
    put(&core, "!b", Some(ONE));
    put(&core, "!a", Some(TWO));
    assert_eq!(told(&core), ["1 Work !b", "2 Folder !a"]);
    put(&core, "!a", None);
    assert_eq!(told(&core), ["1 Work !b", "2 Folder "]);
}

#[test]
fn a_change_to_a_folder_that_is_gone_does_nothing() {
    let core = fresh();
    core.change_space_folders(FolderChange::Add);
    put(&core, "!a", Some(ONE));
    let version = core.space_folders().version();
    core.change_space_folders(FolderChange::Rename(TWO, "Work".to_owned()));
    core.change_space_folders(FolderChange::Remove(TWO));
    core.change_space_folders(FolderChange::SetOpen(TWO, true));
    put(&core, "!a", Some(TWO));
    put(&core, "!a", Some(ONE));
    assert_eq!(told(&core), ["1 Folder !a"]);
    assert_eq!(
        core.space_folders().version(),
        version,
        "nothing is drawn again"
    );
}

#[test]
fn the_folders_are_kept_for_the_next_launch() {
    let kept: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let core = launch(&kept);
    core.change_space_folders(FolderChange::Add);
    core.change_space_folders(FolderChange::Add);
    core.change_space_folders(FolderChange::Rename(TWO, "Games".to_owned()));
    core.change_space_folders(FolderChange::SetOpen(TWO, false));
    put(&core, "!a", Some(TWO));
    core.change_space_folders(FolderChange::Remove(ONE));

    let core = launch(&kept);
    assert_eq!(told(&core), ["2 Games !a"]);
    assert!(
        core.space_folders()
            .snapshot()
            .iter()
            .all(|folder| !folder.open)
    );
    core.change_space_folders(FolderChange::Add);
    assert_eq!(told(&core), ["2 Games !a", "3 Folder "]);
}

#[test]
fn moving_along_the_rail_follows_its_folders() {
    let client = ["!a", "!b", "!c"].into_iter().fold(fake_client(), |client, id| {
        let children = Vec::new();
        let space = RoomSummary {
            kind: RoomKind::Space { children },
            ..room_summary(id)
        };
        client.with_room(space, Vec::new())
    });
    let (core, session) = signed_in_core(&client);
    assert!(block_on(core.start_room_list(&session)).is_ok());
    core.poll_room_list(&session);
    core.change_space_folders(FolderChange::Add);
    put(&core, "!a", Some(ONE));
    put(&core, "!c", Some(ONE));

    let shown = || core.navigation().snapshot().shown.clone();
    assert_eq!(shown(), RailEntry::Home);
    for next in ["!a", "!c", "!b", "!b"] {
        core.move_rail(true);
        assert_eq!(shown(), RailEntry::Space(RoomId::new(next)));
    }
    core.move_rail(false);
    assert_eq!(shown(), RailEntry::Space(RoomId::new("!c")));
}
