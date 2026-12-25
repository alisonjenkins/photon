//! Folders of spaces (backlog B98), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RailEntry;
use photon_api::room_menu::DropAt;
use photon_api::room_menu::RoomMove;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::space_folders::FolderChange;
use photon_api::space_folders::FolderId;
use photon_api::space_folders::RailPart;
use photon_api::space_folders::SpaceFoldersApi;
use photon_client::RoomKind;
use photon_client::RoomSummary;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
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

/// Signed in, with the spaces A, B and C.
fn with_spaces() -> (FakeClient, FakeCore, Session<SignedIn>) {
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
    (client, core, session)
}

#[test]
fn moving_along_the_rail_follows_its_folders() {
    let (_, core, _) = with_spaces();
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

/// The spaces on the rail, from the top.
fn on_rail(core: &FakeCore) -> String {
    let nav = core.navigation().snapshot();
    let spaces = nav.rail.iter().filter_map(|item| match &item.entry {
        RailEntry::Space(space) => Some(space.to_string()),
        _ => None,
    });
    spaces.collect()
}

/// Each space's order, from A to C.
fn orders(client: &FakeClient) -> Vec<Option<String>> {
    let mut rooms = block_on(client.room_list()).expect("signed in");
    rooms.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    rooms.into_iter().map(|room| room.marks.space_order).collect()
}

#[test]
fn a_space_is_moved_and_a_second_move_changes_only_the_two() {
    let (client, core, session) = with_spaces();
    let part = |space: &str| RailPart::Space(RoomId::new(space));
    let to = |space: &str, step| core.move_on_rail(&session, &part(space), step);
    let before = on_rail(&core);
    assert_eq!(before, "!a!b!c");

    let down = to("!a", RoomMove::Down).expect("there is room");
    assert!(to("!c", RoomMove::Up).is_none(), "two moves at once");
    assert_eq!(block_on(down), Ok(()));
    core.poll_room_list(&session);
    assert_eq!(on_rail(&core), "!b!a!c");
    let first = orders(&client);
    assert!(first.iter().all(Option::is_some));

    let up = to("!c", RoomMove::Up).expect("there is room");
    assert_eq!(block_on(up), Ok(()));
    core.poll_room_list(&session);
    assert_eq!(on_rail(&core), "!b!c!a");
    let second = orders(&client);
    assert_eq!(second[1], first[1], "the space that stayed was written again");
    assert_eq!((&second[0], &second[2]), (&first[2], &first[0]));
}

#[test]
fn a_move_that_is_refused_says_so_and_can_be_tried_again() {
    let (client, core, session) = with_spaces();
    let part = RailPart::Space(RoomId::new("!b"));
    client.fail_next(Operation::TagRoom, "secret-internal-detail");
    let up = core.move_on_rail(&session, &part, RoomMove::Up);
    assert!(block_on(up.expect("there is room")).is_err());
    let up = core.move_on_rail(&session, &part, RoomMove::Up);
    assert_eq!(block_on(up.expect("the first ended")), Ok(()));
    core.poll_room_list(&session);
    assert_eq!(on_rail(&core), "!b!a!c");
}

#[test]
fn a_space_dragged_beside_one_in_a_folder_joins_it_there() {
    let (_, core, session) = with_spaces();
    let part = |space: &str| RailPart::Space(RoomId::new(space));
    core.change_space_folders(FolderChange::Add);
    let work = FolderId(1);
    core.change_space_folders(FolderChange::Put(RoomId::new("!a"), Some(work)));

    let drop = core.drop_on_rail(&session, &part("!c"), &part("!a"), DropAt::Above);
    assert_eq!(block_on(drop.expect("the order changes")), Ok(()));
    core.poll_room_list(&session);
    assert_eq!(on_rail(&core), "!c!a!b");
    let held = || core.space_folders().snapshot()[0].spaces.len();
    assert_eq!(held(), 2);

    // Out of it, and next to it: only the folder changes.
    let drop = core.drop_on_rail(&session, &part("!a"), &part("!b"), DropAt::Above);
    assert!(drop.is_none());
    assert_eq!((held(), on_rail(&core)), (1, "!c!a!b".to_owned()));
}
