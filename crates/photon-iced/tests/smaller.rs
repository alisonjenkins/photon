//! Large pictures are made smaller before they are sent, when the card is told so.
#![allow(clippy::expect_used)]

mod support;

use std::path::PathBuf;

use iced::futures::executor::block_on;
use image::Rgb;
use image::RgbImage;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::send_files::MAKE_SMALLER;
use photon_iced::send_files::SEND_FILES;
use photon_iced::send_files::SendFilesMsg;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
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
            ItemContent::Image { body: name, .. } | ItemContent::File { name, .. } => {
                Some(name.clone())
            }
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
