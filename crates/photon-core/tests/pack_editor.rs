//! Making and changing a room's packs of custom emoji and stickers.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;

use photon_api::DraftId;
use photon_api::RoomId;
use photon_api::image_packs::ImagePacksApi;
use photon_api::image_packs::PackUse;
use photon_api::pack_editor::PackEdit;
use photon_api::pack_editor::PackEditorApi;
use photon_api::pack_editor::PackFailure;
use photon_api::pack_editor::PackFile;
use photon_api::pack_editor::RoomPacksVm;
use photon_api::rooms::RoomsApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::fresh_signed_in;
use support::room_summary;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";
const CATS: &str = r#"{"images":{"cat":{"url":"mxc://example.org/cat"}},"pack":{"display_name":"Cats"}}"#;

fn client(may_change: bool) -> FakeClient {
    let mut room = room_summary(ROOM);
    room.powers.edit_room = may_change;
    fake_client().with_room(room, Vec::new())
}

fn opened(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room_packs(&session, &RoomId::new(ROOM)));
    (core, session)
}

fn shown(core: &FakeCore) -> RoomPacksVm {
    (*core.room_packs().snapshot()).clone().expect("the packs are open")
}

/// The room's packs: what each is called, and how many pictures it has.
fn listed(core: &FakeCore) -> Vec<(String, usize)> {
    let packs = shown(core).packs;
    packs
        .iter()
        .map(|pack| (pack.name.to_string(), pack.pictures))
        .collect()
}

fn run(sent: Option<BoxFuture<()>>) {
    block_on(sent.expect("it can be done now"));
}

fn png(name: &str) -> PackFile {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(16, 16)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a png");
    PackFile {
        name: name.to_owned(),
        bytes: bytes.into_inner(),
    }
}

#[test]
fn a_new_pack_is_made_and_offered_at_once() {
    let client = client(true);
    let (core, session) = opened(&client);
    let here = DraftId::Composer(RoomId::new(ROOM));
    let read = || core.read_packs(&session, &here).map(block_on).is_some();
    assert!(read());
    assert_eq!(listed(&core), []);

    core.new_pack();
    core.change_pack(PackEdit::Name("Dogs".to_owned()));
    run(core.add_to_pack(&session, vec![png("good boy.png"), png("puppy.png")]));
    core.change_pack(PackEdit::Use {
        at: 1,
        kind: PackUse::Emoji,
        on: false,
    });
    assert_eq!(client.uploads().len(), 2);
    assert_eq!(listed(&core), [], "nobody has it yet");
    run(core.save_pack(&session));

    assert_eq!(listed(&core), [("Dogs".to_owned(), 2)]);
    assert_eq!(shown(&core).draft, None);
    assert!(read(), "the pickers read anew");
    let packs = core.packs(&here, PackUse::Emoji, "").packs;
    let names = packs.iter().flat_map(|pack| pack.pictures.iter());
    let names: Vec<_> = names.map(|picture| &*picture.name).collect();
    assert_eq!(names, ["good_boy"]);
}

#[test]
fn a_file_that_is_no_picture_is_named_and_the_rest_is_added() {
    let (core, session) = opened(&client(true));
    core.new_pack();
    let words = PackFile {
        name: "words.txt".to_owned(),
        bytes: b"words".to_vec(),
    };
    run(core.add_to_pack(&session, vec![words, png("cat.png")]));
    let shown = shown(&core);
    assert_eq!(shown.draft.expect("the pack").pictures.len(), 1);
    assert_eq!(shown.failure, Some(PackFailure::Refused(["words.txt".into()].into())));
}

#[test]
fn pictures_chosen_by_one_account_are_not_uploaded_by_the_next() {
    let client = client(true);
    let (core, session) = opened(&client);
    core.new_pack();
    let adding = core.add_to_pack(&session, vec![png("cat.png"), png("dog.png")]);
    drop(block_on(core.sign_out(session)));
    let _next = fresh_signed_in(&core);
    run(adding);
    assert_eq!(client.uploads().len(), 0);
}

#[test]
fn a_change_somebody_else_made_is_not_written_over() {
    let client = client(true).with_image_pack(ROOM, "cats", CATS);
    let (core, session) = opened(&client);
    core.edit_pack("cats");
    core.change_pack(PackEdit::Name("Lions".to_owned()));
    let theirs = CATS.replace("Cats", "Tigers");
    client.set_image_pack(ROOM, "cats", &theirs);
    run(core.save_pack(&session));
    let shown = shown(&core);
    assert_eq!(shown.failure, Some(PackFailure::ChangedMeanwhile));
    let name = shown.draft.map(|draft| draft.name);
    assert_eq!(name.as_deref(), Some("Lions"), "what was typed stays");
}

#[test]
fn a_failed_save_can_be_tried_again() {
    let client = client(true).with_image_pack(ROOM, "cats", CATS);
    let (core, session) = opened(&client);
    core.edit_pack("cats");
    assert!(core.save_pack(&session).is_none(), "nothing has changed");
    core.change_pack(PackEdit::Name("Lions".to_owned()));
    client.fail_next(Operation::SetPack, "offline");
    run(core.save_pack(&session));
    assert!(matches!(shown(&core).failure, Some(PackFailure::Server(_))));
    run(core.save_pack(&session));
    assert_eq!(listed(&core), [("Lions".to_owned(), 1)]);
}

#[test]
fn a_pack_is_taken_away() {
    let client = client(true).with_image_pack(ROOM, "cats", CATS);
    let (core, session) = opened(&client);
    assert_eq!(listed(&core), [("Cats".to_owned(), 1)]);
    run(core.delete_pack(&session, "cats"));
    assert_eq!(listed(&core), []);
}

#[test]
fn without_the_power_the_packs_are_only_shown() {
    let client = client(false).with_image_pack(ROOM, "cats", CATS);
    let (core, session) = opened(&client);
    assert_eq!(listed(&core).len(), 1);
    core.edit_pack("cats");
    core.new_pack();
    assert_eq!(shown(&core).draft, None);
    assert!(core.delete_pack(&session, "cats").is_none());
}

#[test]
fn an_answer_for_a_closed_room_is_dropped() {
    let client = client(true).with_image_pack(ROOM, "cats", CATS);
    let (core, session) = opened(&client);
    let read = core.open_room_packs(&session, &RoomId::new(ROOM));
    core.close_room_packs();
    block_on(read);
    assert!(core.room_packs().snapshot().is_none());
}
