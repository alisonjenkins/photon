//! Large pictures and videos are made smaller before they are sent, when the card is told so.
#![allow(clippy::expect_used)]

mod support;

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use iced::futures::executor::block_on;
use image::Rgb;
use image::RgbImage;
use photon_api::RoomId;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_core::device_check::CheckDevices;
use photon_iced::send_files::MAKE_SMALLER;
use photon_iced::send_files::Place;
use photon_iced::send_files::SEND_FILES;
use photon_iced::send_files::SendFilesArea;
use photon_iced::send_files::SendFilesMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_native::files::FoundFile;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeCamera;
use photon_platform::video_player::VideoClip;
use photon_platform::video_reader::VideoReader;
use photon_types::I420Frame;
use support::click;
use support::client;
use support::room;
use support::send;
use support::shell;
use support::shows;

const GENERAL: &str = "!general:example.org";

/// General open, with the files of `folder` dropped on the window.
fn dropped(files: &[PathBuf]) -> (Shell<FakeCore>, FakeClient) {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let mut shell = shell(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    for file in files {
        let dropped = SendFilesMsg::Dropped(file.clone());
        send(&mut shell, Message::SendFiles(dropped));
    }
    (shell, client)
}

/// What each file in the room is called. A WebP made smaller is sent as a JPEG, which shows
/// in its name.
fn names(client: &FakeClient) -> Vec<String> {
    let items = block_on(client.open_timeline(GENERAL)).expect("the room's timeline");
    let name = |body: &ItemBody| match body {
        ItemBody::Event(event) => match &event.content {
            ItemContent::Image { body: name, .. }
            | ItemContent::File { name, .. }
            | ItemContent::Video { name, .. } => Some(name.clone()),
            _ => None,
        },
        _ => None,
    };
    items.iter().filter_map(|item| name(&item.body)).collect()
}

/// A picture that no format makes small.
fn large(folder: &tempfile::TempDir) -> PathBuf {
    let path = folder.path().join("wide.webp");
    let mut seed = 1_u32;
    let picture = RgbImage::from_fn(3000, 60, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, red, green, blue] = seed.to_be_bytes();
        Rgb([red, green, blue])
    });
    picture.save(&path).expect("the file is written");
    path
}

#[test]
fn large_pictures_go_as_they_are_or_smaller_and_the_choice_is_kept() {
    let folder = tempfile::tempdir().expect("a folder");
    let wide = large(&folder);
    let notes = folder.path().join("notes.txt");
    std::fs::write(&notes, "notes").expect("the file is written");

    let (mut shell, client) = dropped(&[wide.clone(), notes]);
    click(&mut shell, SEND_FILES);
    assert_eq!(names(&client), ["wide.webp", "notes.txt"]);

    let again = |shell: &mut Shell<FakeCore>| {
        send(shell, Message::SendFiles(SendFilesMsg::Dropped(wide.clone())));
    };
    again(&mut shell);
    click(&mut shell, MAKE_SMALLER);
    click(&mut shell, SEND_FILES);
    again(&mut shell);
    click(&mut shell, SEND_FILES);
    assert_eq!(names(&client), ["wide.webp", "notes.txt", "wide.jpg", "wide.jpg"]);
}

#[test]
fn the_choice_is_not_offered_for_files_it_does_nothing_to() {
    let folder = tempfile::tempdir().expect("a folder");
    let notes = folder.path().join("notes.txt");
    std::fs::write(&notes, "notes").expect("the file is written");
    let (shell, _) = dropped(&[notes]);
    assert!(shows(&shell, "notes.txt"));
    assert!(!shows(&shell, MAKE_SMALLER));
}

/// Reads no video.
struct NoReader;

impl VideoReader for NoReader {
    fn read(
        &self,
        _: &VideoClip,
        _: &mut dyn FnMut(Duration, I420Frame) -> ControlFlow<()>,
    ) -> bool {
        false
    }
}

#[test]
fn a_large_video_is_offered_where_it_can_be_made_smaller() {
    let folder = tempfile::tempdir().expect("a folder");
    let film = folder.path().join("film.mp4");
    std::fs::write(&film, vec![0; 4_000_000]).expect("the file is written");
    let (mut shell, client) = dropped(&[film]);
    assert!(!shows(&shell, MAKE_SMALLER), "nothing here decodes it");

    shell.core().use_video_reader(Arc::new(NoReader));
    shell.core().device_checks().use_devices(CheckDevices {
        audio: Arc::new(FakeAudioDevices::default()),
        camera: Arc::new(FakeCamera::default()),
        encoders: Arc::new(FakeCallEncoders::new()),
    });
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, MAKE_SMALLER);
    click(&mut shell, SEND_FILES);
    assert_eq!(names(&client), ["film.mp4"], "what cannot be read goes as it is");
}

#[test]
fn the_card_says_how_far_a_video_is() {
    let mut area = SendFilesArea::default();
    let place = Place {
        room: RoomId::new(GENERAL),
        thread: None,
    };
    let film = FoundFile {
        path: PathBuf::from("film.mp4"),
        filename: "film.mp4".to_owned(),
        bytes: 4_000_000,
    };
    area.add(place, vec![Ok(film)]);
    let _ = area.start();
    area.shrinking = Some(40);
    let mut card = iced_test::simulator(area.card().expect("the card"));
    assert!(card.find("Making the video smaller: 40 %").is_ok());
}
