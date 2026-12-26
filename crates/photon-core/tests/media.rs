//! Pictures and saved files through `MediaApi`, with no Bevy and no network: the contract
//! suite over the fake port, and how a picture's media is found.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use photon_client::fake::FakeClient;
use photon_client::{ItemBody, ItemContent, Media};
use photon_api::contract::media::{MediaSubject, Opened, media_contract};
use photon_api::media::{MediaApi, MediaFailed, MediaKey, PictureSize, SavedFile};
use photon_api::session::BoxFuture;
use photon_api::timeline::TimelineApi;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{
    block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary,
};

struct Fake {
    core: FakeCore,
    client: FakeClient,
    // Kept so the folders outlive the checks that use them.
    folders: std::cell::RefCell<Vec<tempfile::TempDir>>,
}

impl Fake {
    fn new() -> Self {
        let client = fake_client();
        let core = fake_core(&client);
        let _ = fresh_signed_in(&core);
        Self {
            core,
            client,
            folders: std::cell::RefCell::default(),
        }
    }
}

impl MediaApi for Fake {
    fn picture(&self, key: &MediaKey, size: PictureSize) -> photon_api::media::PictureRequest {
        self.core.picture(key, size)
    }
    fn downloads(&self) -> Arc<photon_api::Observable<Vec<photon_api::media::Download>>> {
        self.core.downloads()
    }
    fn saving_line(&self, requested: &str) -> String {
        self.core.saving_line(requested)
    }
    fn save_file(
        &self,
        key: &MediaKey,
        name: &str,
    ) -> Result<BoxFuture<Result<SavedFile, MediaFailed>>, MediaFailed> {
        self.core.save_file(key, name)
    }
    fn open_saved(&self, file: &SavedFile) -> Result<(), MediaFailed> {
        self.core.open_saved(file)
    }

    fn show_saved(&self, file: &SavedFile) -> Result<(), MediaFailed> {
        self.core.show_saved(file)
    }
}

impl MediaSubject for Fake {
    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn serve(&self, key: &str, bytes: Vec<u8>) {
        self.client.set_media(key, bytes);
    }

    fn png(&self, width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([40, 120, 220, 255]))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode test png");
        bytes
    }

    fn use_downloads(&self, opened: Opened) -> PathBuf {
        let folder = tempfile::tempdir().expect("temp dir");
        let path = folder.path().to_owned();
        self.folders.borrow_mut().push(folder);
        self.core.use_downloads(
            Some(path.clone()),
            Arc::new(move |opening| {
                opened.lock().expect("opener lock").push(opening.to_owned());
                Ok(())
            }),
        );
        path
    }
}

#[test]
fn the_fake_core_passes_the_media_contract() {
    let result = media_contract(Fake::new);
    assert!(result.is_ok(), "{}", result.expect_err("checked above"));
}

/// A finished load wakes the idle UI, so the picture replaces its placeholder now and not
/// with the next unrelated frame.
#[test]
fn a_finished_picture_wakes_the_idle_ui() {
    use photon_platform::ui_wake;
    let subject = Fake::new();
    subject.serve("mxc://example.org/wake", subject.png(8, 8));
    // The hook is process-wide; a no-op one makes `wakes` count the requests that reach it.
    ui_wake::install(|| {});
    let before = ui_wake::wakes();
    ui_wake::frame_started();
    let request = subject.picture(
        &MediaKey::new("mxc://example.org/wake"),
        PictureSize::Avatar,
    );
    block_on(request.load.expect("work to run"));
    assert!(ui_wake::wakes() > before);
}

/// A picture in the open room is fetched as the room has it, with the sender's thumbnail
/// and encryption details, not as plain media rebuilt from its key.
#[test]
fn a_pictures_media_is_found_in_the_open_room() {
    let subject = Fake::new();
    let mut item = message_from_other("pic", "a picture");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Image {
            body: "a picture".to_owned(),
            media: Media::plain_with_thumbnail("mxc://example.org/full", "mxc://example.org/thumb"),
            width: None,
            height: None,
            moves: false,
        };
    }
    let room = "!pics:example.org";
    let _ = subject
        .client
        .clone()
        .with_room(room_summary(room), vec![item]);
    block_on(subject.core.port().open_room(room.to_owned())).expect("the room opens");
    subject.core.show_room(Some(room));
    subject.core.pump();

    let found = subject
        .core
        .timeline_service()
        .media_for("mxc://example.org/full")
        .expect("the room's picture");
    assert!(format!("{found:?}").contains("mxc://example.org/thumb"));
    assert!(
        subject
            .core
            .timeline_service()
            .media_for("mxc://example.org/other")
            .is_none()
    );
}

/// A finished save wakes the idle UI, so "Saving…" gives way to the outcome now and not with
/// the next unrelated frame.
#[test]
fn a_finished_save_wakes_the_idle_ui() {
    use photon_platform::ui_wake;
    let subject = Fake::new();
    let _ = subject.use_downloads(Opened::default());
    subject.serve("mxc://example.org/saved", b"one".to_vec());
    ui_wake::install(|| {});
    let before = ui_wake::wakes();
    ui_wake::frame_started();
    let work = subject
        .save_file(&MediaKey::new("mxc://example.org/saved"), "a.txt")
        .expect("a folder is set");
    block_on(work).expect("saved");
    assert!(ui_wake::wakes() > before);
}

/// A page has no folder: it hands each file to the browser, which saves it where it saves
/// everything. Nothing here can open such a file afterwards.
#[test]
fn a_page_hands_a_file_to_the_browser() {
    type Handed = Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;
    let subject = Fake::new();
    let key = MediaKey::new("mxc://example.org/handed");
    subject.serve(key.as_str(), b"one".to_vec());
    let handed = Handed::default();
    let taken = Arc::clone(&handed);
    subject.core.use_hand_over(Arc::new(move |name, bytes| {
        let file = (name.to_owned(), bytes.to_vec());
        taken.lock().expect("handed lock").push(file);
        Ok(())
    }));
    let work = subject
        .save_file(&key, "../notes.txt")
        .expect("the browser takes it");
    let saved = block_on(work).expect("handed over");
    let name = saved.name().to_owned();
    assert!(!name.contains('/'), "{name} is more than a name");
    assert_eq!(*handed.lock().expect("handed lock"), [(name, b"one".to_vec())]);
    assert!(!saved.is_in_reach());

    subject
        .core
        .use_hand_over(Arc::new(|_, _| Err(std::io::Error::other("refused"))));
    let work = subject.save_file(&key, "b.txt").expect("it is asked");
    assert!(matches!(block_on(work), Err(MediaFailed::Write { .. })));

    // A folder comes first where there is one.
    let folder = subject.use_downloads(Opened::default());
    let work = subject.save_file(&key, "c.txt").expect("a folder is set");
    let saved = block_on(work).expect("saved");
    assert!(saved.is_in_reach());
    assert_eq!(saved.path(), folder.join("c.txt"));
}
