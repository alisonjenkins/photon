//! The lines in a room that the appearance page leaves out, in the room on screen, in the
//! next one, and at the next start.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::RoomId;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::timeline::TimelineApi;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::MemberChange;
use photon_client::NameChange;
use photon_client::TimelineItem;
use photon_client::UtdReason;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use photon_core::settings::MemoryStorage;
use photon_core::settings::SettingsService;
use photon_core::settings::SettingsStorage;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";
const ODD: &str = "!odd:example.org";

fn member(id: &str, change: MemberChange) -> TimelineItem {
    let mut item = message_from_other(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Member {
            user_id: "@ana:example.org".to_owned(),
            name: Some("Ana".to_owned()),
            change,
        };
    }
    item
}

fn renamed(id: &str) -> TimelineItem {
    let name = NameChange {
        old: Some("Ana".to_owned()),
        new: Some("Anna".to_owned()),
    };
    member(
        id,
        MemberChange::Profile {
            name: Some(name),
            avatar: false,
        },
    )
}

/// An event of a kind the timeline has no content for.
fn unsupported(id: &str, event_type: &str) -> TimelineItem {
    let mut item = message_from_other(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Unsupported {
            event_type: event_type.to_owned(),
        };
    }
    item
}

/// Everything there is no content for: deleted, deleted with a thread, unknown, known by name
/// and not decrypted.
fn odd_ones() -> Vec<TimelineItem> {
    let mut threaded = unsupported("deleted-thread", "redacted");
    let mut locked = unsupported("locked", "m.room.encrypted");
    if let ItemBody::Event(event) = &mut threaded.body {
        event.thread_replies = 2;
    }
    if let ItemBody::Event(event) = &mut locked.body {
        event.decryption = Decryption::UnableToDecrypt {
            reason: UtdReason::MissingKey,
        };
    }
    vec![
        unsupported("deleted", "redacted"),
        threaded,
        unsupported("unknown", "org.example.game"),
        unsupported("location", "m.beacon_info"),
        locked,
    ]
}

fn memory() -> Arc<dyn SettingsStorage> {
    Arc::new(MemoryStorage::default())
}

/// A core over two rooms, with `ROOM` open, that keeps its settings in `storage`.
fn started(storage: &Arc<dyn SettingsStorage>) -> FakeCore {
    let client = fake_client()
        .with_room(
            room_summary(ROOM),
            vec![
                message_from_other("hello", "hello"),
                member("joined", MemberChange::Joined),
                member("accepted", MemberChange::InviteAccepted),
                renamed("renamed"),
                member("invited", MemberChange::Invited),
                member("kicked", MemberChange::Kicked),
                member("banned", MemberChange::Banned),
                member("left", MemberChange::Left),
                message_from_other("bye", "bye"),
            ],
        )
        .with_room(
            room_summary(OTHER),
            vec![
                member("came", MemberChange::Joined),
                message_from_other("hi", "hi"),
            ],
        )
        .with_room(room_summary(ODD), odd_ones());
    let settings = SettingsService::new(Arc::clone(storage), Some(PathBuf::from("/data")), || {});
    let core = fake_core(&client).with_settings(settings);
    let _session = fresh_signed_in(&core);
    show(&core, ROOM);
    core
}

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(RoomId::new(room).as_str()));
    core.pump();
}

fn ids(core: &FakeCore) -> Vec<String> {
    let timeline = core.timeline().snapshot();
    timeline.rows.iter().map(|row| row.id.to_string()).collect()
}

fn set(core: &FakeCore, row: &'static str, show: bool) {
    core.edit_setting("appearance", row, Edit::Toggle(show))
        .expect("it is taken");
}

#[test]
fn joins_and_leaves_go_and_come_back_and_what_others_did_stays() {
    let core = started(&memory());
    let everything = ids(&core);
    assert_eq!(everything.len(), 9, "{everything:?}");

    set(&core, "joins", false);
    assert_eq!(
        ids(&core),
        ["hello", "renamed", "invited", "kicked", "banned", "bye"]
    );

    set(&core, "joins", true);
    assert_eq!(ids(&core), everything);
}

#[test]
fn name_changes_are_a_choice_of_their_own() {
    let core = started(&memory());

    set(&core, "profile-changes", false);

    let shown = ids(&core);
    assert!(!shown.contains(&"renamed".to_owned()), "{shown:?}");
    assert!(shown.contains(&"joined".to_owned()), "{shown:?}");
}

#[test]
fn the_choice_holds_in_the_next_room_and_at_the_next_start() {
    let storage = memory();
    let core = started(&storage);
    set(&core, "joins", false);

    show(&core, OTHER);
    assert_eq!(ids(&core), ["hi"]);

    let later = started(&storage);
    assert!(!ids(&later).contains(&"left".to_owned()));
}

#[test]
fn deleted_and_unknown_messages_are_a_choice_each() {
    let core = started(&memory());
    show(&core, ODD);
    let everything = ids(&core);
    assert_eq!(everything.len(), 5, "{everything:?}");

    set(&core, "deleted", false);
    assert_eq!(
        ids(&core),
        ["deleted-thread", "unknown", "location", "locked"],
        "a thread stays open to read"
    );

    set(&core, "deleted", true);
    set(&core, "unknown", false);
    assert_eq!(
        ids(&core),
        ["deleted", "deleted-thread", "location", "locked"],
        "only what nothing is known of goes"
    );
}
