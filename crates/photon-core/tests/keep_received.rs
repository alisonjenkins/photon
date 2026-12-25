//! Saving the pictures others send as they come (spec 021 B79), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;
use std::sync::Arc;

use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi;
use photon_api::show_media::ShowMediaApi;
use photon_client::Media;
use photon_client::ReceivedPicture;
use photon_client::ShowMedia;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use support::{block_on, fake_client, settle, signed_in_core, spawn_here};
use tempfile::TempDir;

const CAT: &str = "mxc://example.org/cat";
/// Long after any time this test runs at.
const LATER: u64 = 4_102_444_800_000;

struct World {
    client: FakeClient,
    core: FakeCore,
    session: Session<SignedIn>,
    downloads: TempDir,
}

fn png() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(4, 3)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("a picture is written");
    bytes.into_inner()
}

impl World {
    fn new(shows: ShowMedia) -> Self {
        let client = fake_client().with_show_media(shows);
        client.set_media(CAT, png());
        let (core, session) = signed_in_core(&client);
        core.calls()
            .wire(Arc::new(core.port().call_builder()), spawn_here());
        let downloads = TempDir::new().expect("a folder");
        core.use_downloads(Some(downloads.path().to_owned()), Arc::new(|_| Ok(())));
        Self {
            client,
            core,
            session,
            downloads,
        }
    }

    /// With the choice of pictures known, and saving turned on.
    fn saving(shows: ShowMedia) -> Self {
        let world = Self::new(shows);
        world.know();
        world.turn(true);
        world
    }

    fn know(&self) {
        block_on(self.core.read_show_media(&self.session, true));
    }

    fn turn(&self, on: bool) {
        self.core
            .edit_setting("privacy", "keep-received", Edit::Toggle(on))
            .expect("the row takes the edit");
    }

    fn send(&self, picture: ReceivedPicture) {
        self.core.port().deliver_received(picture);
        self.poll();
    }

    /// Poll as the frontend does each time the core wakes it.
    fn poll(&self) {
        for _ in 0..4 {
            self.core.poll_room_list(&self.session);
            settle();
        }
    }

    /// The names of the saved files, sorted, without the day.
    fn saved(&self) -> Vec<String> {
        let Ok(files) = std::fs::read_dir(self.downloads.path().join("Photon")) else {
            return Vec::new();
        };
        let mut names: Vec<_> = files
            .flatten()
            .map(|file| file.file_name().to_string_lossy().chars().skip(11).collect())
            .collect();
        names.sort();
        names
    }
}

fn picture(event: &str, name: &str) -> ReceivedPicture {
    ReceivedPicture {
        event_id: event.to_owned(),
        sender: "@bob:example.org".to_owned(),
        sent_ms: LATER,
        public_room: false,
        name: name.to_owned(),
        caption: None,
        size: None,
        media: Media::plain(CAT),
    }
}

#[test]
fn nothing_is_saved_until_it_is_turned_on() {
    let world = World::new(ShowMedia::Always);
    world.know();
    world.send(picture("$a", "cat.png"));
    world.turn(true);
    world.poll();
    assert!(world.saved().is_empty(), "{:?}", world.saved());

    world.send(picture("$b", "dog.png"));
    assert_eq!(world.saved(), ["dog.png"]);
    world.turn(false);
    world.send(picture("$c", "cow.png"));
    assert_eq!(world.saved(), ["dog.png"]);
}

#[test]
fn several_at_once_are_all_saved_and_each_only_once() {
    let world = World::saving(ShowMedia::Always);
    for event in ["$a", "$b"] {
        world.core.port().deliver_received(picture(event, "image.png"));
    }
    world.send(picture("$a", "image.png"));
    world.send(picture("$b", "image.png"));
    assert_eq!(world.saved(), ["image (1).png", "image.png"]);
}

#[test]
fn a_picture_that_stays_covered_is_not_fetched_or_saved() {
    let world = World::saving(ShowMedia::Private);
    world.send(ReceivedPicture {
        public_room: true,
        ..picture("$a", "cat.png")
    });
    assert!(world.saved().is_empty());
    world
        .core
        .edit_setting("privacy", "hidden-words", Edit::Text("spider".to_owned()))
        .expect("the row takes the edit");
    world.send(ReceivedPicture {
        caption: Some("A Spider!".to_owned()),
        ..picture("$b", "cat.png")
    });
    assert!(world.saved().is_empty());
    world.send(picture("$c", "cat.png"));
    assert_eq!(world.saved(), ["cat.png"]);
}

#[test]
fn pictures_wait_until_it_is_known_which_ones_show() {
    let world = World::new(ShowMedia::Always);
    world.turn(true);
    world.send(picture("$a", "cat.png"));
    assert!(world.saved().is_empty());
    world.know();
    world.poll();
    assert_eq!(world.saved(), ["cat.png"]);
}

#[test]
fn the_file_itself_never_lands_on_the_disk() {
    let world = World::saving(ShowMedia::Always);
    let mut hiding = png();
    hiding.extend_from_slice(b"something hidden");
    world.client.set_media(CAT, hiding);
    world.send(picture("$a", "cat.png"));
    let folder = world.downloads.path().join("Photon");
    let file = std::fs::read_dir(folder)
        .expect("the folder is made")
        .flatten()
        .next()
        .expect("a copy is saved");
    let bytes = std::fs::read(file.path()).expect("the copy is read");
    assert!(image::load_from_memory(&bytes).is_ok());
    assert!(!bytes.windows(6).any(|part| part == b"hidden"));

    world.client.set_media(CAT, b"#!/bin/sh".to_vec());
    world.send(picture("$b", "run.sh"));
    assert_eq!(world.saved(), ["cat.png"]);
}
