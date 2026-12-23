//! The menu of a picture in a message, and copying a picture (backlog row B77).
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use iced::Event;
use iced::mouse;
use photon_api::media::MediaKey;
use photon_api::media::Picture;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::TimelineItem;
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::image_viewer;
use photon_iced::image_viewer::viewer_key;
use photon_iced::picture_menu::COPY;
use photon_iced::picture_menu::OPEN;
use photon_iced::picture_menu::PictureCopies;
use photon_iced::picture_menu::PictureMenuMsg;
use photon_iced::picture_menu::SAVE;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::timeline::TimelineMsg;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::shows;

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";
const CAT: &str = "mxc://example.org/cat";
const DOG: &str = "mxc://example.org/dog";
const NOTES: &str = "mxc://example.org/notes";

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([40, 120, 220, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

fn from_bob(id: &str, content: ItemContent) -> TimelineItem {
    let mut item = message_from_bob(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = content;
    }
    item
}

fn picture(id: &str, name: &str, mxc: &str) -> TimelineItem {
    from_bob(
        id,
        ItemContent::Image {
            body: name.to_owned(),
            media: Media::plain(mxc),
            width: None,
            height: None,
            moves: false,
        },
    )
}

type Copied = Arc<Mutex<Vec<Picture>>>;

/// General, open on a large cat, a dog the server lacks, and a file. What is copied is kept
/// in the list handed back, or refused while `refuse` says so.
fn opened(refuse: bool) -> (Shell<FakeCore>, Copied) {
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![
                picture("p1", "cat.png", CAT),
                picture("p2", "dog.png", DOG),
                from_bob(
                    "f1",
                    ItemContent::File {
                        name: "notes.txt".to_owned(),
                        caption: None,
                        size: Some(3),
                        media: Media::plain(NOTES),
                    },
                ),
            ],
        )
        .with_room(room(RANDOM, "Random"), Vec::new());
    client.set_media(CAT, png(1200, 600));
    let copied = Copied::default();
    let kept = Arc::clone(&copied);
    let mut shell = support::shell(client).with_picture_copies(PictureCopies::new(move |copy| {
        let kept = Arc::clone(&kept);
        Box::pin(async move {
            if refuse {
                return Err("the clipboard is busy".to_owned());
            }
            kept.lock().expect("copied").push(copy);
            Ok(())
        })
    }));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, copied)
}

fn sizes(copied: &Copied) -> Vec<(u32, u32)> {
    copied
        .lock()
        .expect("copied")
        .iter()
        .map(|picture| (picture.width, picture.height))
        .collect()
}

fn open_menu(shell: &mut Shell<FakeCore>, row: &str) {
    send(shell, Message::PictureMenu(PictureMenuMsg::Open(row.into())));
}

#[test]
fn the_menu_copies_the_whole_picture_not_the_shrunk_one() {
    let (mut shell, copied) = opened(false);
    assert!(!shows(&shell, COPY), "the menu shows before a right click");
    open_menu(&mut shell, "p1");
    click(&mut shell, COPY);
    assert_eq!(sizes(&copied), [(1200, 600)]);
    assert!(shows(&shell, "Copied cat.png."), "nothing says it was copied");
    assert!(!shows(&shell, COPY), "the menu stayed open");
}

#[test]
fn a_right_click_on_the_picture_opens_its_menu() {
    let (mut shell, _copied) = opened(false);
    let pressed: Vec<Message> = {
        let mut ui = iced_test::simulator(shell.view());
        let place = ui.find("cat.png").expect("the cat's name");
        ui.point_at(place.bounds().center());
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right));
        let _ = ui.simulate([press]);
        ui.into_messages().collect()
    };
    for message in pressed {
        send(&mut shell, message);
    }
    for line in [COPY, SAVE, OPEN] {
        assert!(shows(&shell, line), "the menu lacks {line}");
    }
}

#[test]
fn the_menu_saves_the_picture_and_opens_it_in_another_app() {
    let (mut shell, copied) = opened(false);
    let folder = tempfile::tempdir().expect("temp dir");
    let seen: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let record = Arc::clone(&seen);
    shell.core().use_downloads(
        Some(folder.path().to_owned()),
        Arc::new(move |path| {
            record.lock().expect("seen").push(path.to_owned());
            Ok(())
        }),
    );
    open_menu(&mut shell, "p1");
    click(&mut shell, SAVE);
    assert!(folder.path().join("cat.png").exists(), "it was not saved");
    assert!(seen.lock().expect("seen").is_empty(), "saving opened it");
    assert!(!shows(&shell, SAVE), "the menu stayed open");
    open_menu(&mut shell, "p1");
    click(&mut shell, OPEN);
    assert_eq!(seen.lock().expect("seen").len(), 1, "it was not opened");
    assert!(sizes(&copied).is_empty(), "saving copied it");
}

#[test]
fn a_picture_that_cannot_be_fetched_or_copied_says_so() {
    let (mut shell, copied) = opened(false);
    open_menu(&mut shell, "p2");
    click(&mut shell, COPY);
    assert!(shows(&shell, "Couldn't copy dog.png: the picture isn't available."), "a missing picture says nothing");
    assert!(sizes(&copied).is_empty());

    let (mut shell, _copied) = opened(true);
    open_menu(&mut shell, "p1");
    click(&mut shell, COPY);
    assert!(
        shows(&shell, "Couldn't copy cat.png: the clipboard is busy"),
        "a refused copy says nothing"
    );
}

#[test]
fn escape_and_another_room_close_the_menu() {
    let (mut shell, _copied) = opened(false);
    open_menu(&mut shell, "p1");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, COPY), "Escape left it open");
    open_menu(&mut shell, "p1");
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, COPY), "the menu came back with the room");
}

#[test]
fn the_viewer_copies_the_picture_it_shows() {
    let (mut shell, copied) = opened(false);
    click(&mut shell, "cat.png");
    click(&mut shell, image_viewer::COPY);
    assert_eq!(sizes(&copied), [(1200, 600)]);
    let key = iced::keyboard::Key::Character("c".into());
    let pressed = viewer_key(iced::keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::CTRL,
        text: None,
        repeat: false,
    })
    .expect("Ctrl+C is the viewer's");
    send(&mut shell, pressed);
    assert_eq!(sizes(&copied), [(1200, 600); 2]);
}

#[test]
fn a_message_menu_offers_to_copy_its_picture_and_not_a_file() {
    let (mut shell, copied) = opened(false);
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu("f1".into())));
    assert!(!shows(&shell, COPY), "a file is offered as a picture");
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu("p1".into())));
    click(&mut shell, COPY);
    assert_eq!(sizes(&copied), [(1200, 600)]);
}

#[test]
fn copying_again_before_the_first_is_there_copies_only_the_last() {
    let (mut shell, copied) = opened(false);
    let copy = |key: &str| {
        Message::PictureMenu(PictureMenuMsg::Copy {
            key: MediaKey::new(key),
            name: "cat.png".into(),
        })
    };
    // The first fetch is asked for and its task dropped, as if it never ended.
    drop(shell.update(copy(DOG)));
    send(&mut shell, copy(CAT));
    assert_eq!(sizes(&copied).len(), 1);
}
