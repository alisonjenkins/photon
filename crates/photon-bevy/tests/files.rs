//! Saving and opening a message's file, headless, against the client fake and a temporary
//! Downloads folder: files land under a safe, fresh name, only harmless kinds open, and a
//! failed download says so.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use photon_bevy::client_bridge::{ClientHandle, SessionControl};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::files::{Downloads, FileNotice, FileOpener, SaveFileRequested};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{Media, Membership, RoomKind, RoomSummary, UnreadCounts};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const FILE: &str = "mxc://example.org/file";

fn room() -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: "!a:example.org".to_owned(),
        display_name: "General".to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts::default(),
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

struct Harness {
    app: App,
    dir: tempfile::TempDir,
    opened: Arc<Mutex<Vec<PathBuf>>>,
}

fn harness(setup: impl FnOnce(&FakeClient)) -> Harness {
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room(), vec![]);
    client.set_media(FILE, b"file bytes".to_vec());
    setup(&client);
    let dir = tempfile::tempdir().expect("temp dir");
    let opened = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&opened);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ChatLogicPlugin))
        .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client))))
        .insert_resource(Downloads {
            dir: Some(dir.path().to_owned()),
        })
        .insert_resource(FileOpener(Arc::new(move |path: &Path| {
            record.lock().unwrap().push(path.to_owned());
            Ok(())
        })));
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    Harness { app, dir, opened }
}

/// Ask for `name` to be saved, and wait for the notice that ends the save.
fn save(harness: &mut Harness, name: &str, open: bool) -> String {
    harness.app.world_mut().write_message(SaveFileRequested {
        media: Media::plain(FILE),
        name: name.to_owned(),
        open,
    });
    harness.app.update();
    assert!(run_until(&mut harness.app, |w| {
        let text = &w.resource::<FileNotice>().text;
        !text.is_empty() && !text.starts_with("Saving")
    }));
    harness.app.world().resource::<FileNotice>().text.clone()
}

#[test]
fn saving_writes_the_file_and_never_replaces_one() {
    let mut harness = harness(|_| {});

    assert_eq!(
        save(&mut harness, "notes.pdf", false),
        "Saved notes.pdf to Downloads."
    );
    assert_eq!(
        save(&mut harness, "notes.pdf", false),
        "Saved notes (1).pdf to Downloads."
    );

    let dir = harness.dir.path();
    assert_eq!(std::fs::read(dir.join("notes.pdf")).unwrap(), b"file bytes");
    assert_eq!(
        std::fs::read(dir.join("notes (1).pdf")).unwrap(),
        b"file bytes"
    );
    assert!(harness.opened.lock().unwrap().is_empty());
}

#[test]
fn a_name_cannot_leave_the_downloads_folder() {
    let mut harness = harness(|_| {});

    assert_eq!(
        save(&mut harness, "../../escape.txt", false),
        "Saved escape.txt to Downloads."
    );

    assert!(harness.dir.path().join("escape.txt").is_file());
}

#[test]
fn opening_opens_harmless_kinds_only() {
    let mut harness = harness(|_| {});

    assert_eq!(save(&mut harness, "photo.png", true), "Opened photo.png.");
    assert_eq!(
        save(&mut harness, "install.sh", true),
        "Saved install.sh to Downloads. Photon doesn't open this kind of file."
    );

    assert_eq!(
        *harness.opened.lock().unwrap(),
        [harness.dir.path().join("photo.png")]
    );
    assert!(harness.dir.path().join("install.sh").is_file());
}

#[test]
fn a_failed_download_says_so_and_writes_nothing() {
    let mut harness = harness(|client| client.fail_next(Operation::FetchMedia, "server down"));

    let notice = save(&mut harness, "notes.pdf", false);

    assert!(
        notice.starts_with("Couldn't download notes.pdf:"),
        "{notice}"
    );
    assert_eq!(std::fs::read_dir(harness.dir.path()).unwrap().count(), 0);
}
