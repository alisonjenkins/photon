//! Pictures in messages, the picture viewer, and saving or opening a message's file
//! (spec 017 T044, rows 54 to 56).
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use photon_client::fake::FakeClient;
use photon_client::{ItemBody, ItemContent, Media, TimelineItem};
use iced::futures::StreamExt as _;
use iced_test::runtime::task;
use iced_test::simulator;
use iced::mouse::ScrollDelta;
use iced::keyboard::{Event, Key, Location, Modifiers, key::Named};
use photon_api::media::{MediaKey, PictureSize};
use photon_core::{FakeCore, FakePort};
use photon_iced::cards::CardsMsg;
use photon_iced::hidden_pictures::HIDE;
use photon_iced::image_viewer::{
    CLOSE, FIT, NEXT, PREVIOUS, Step, ViewerMsg, ZOOM_IN, ZOOM_OUT, viewer_key,
};
use photon_iced::media::FilesMsg;
use photon_iced::media::Shown;
use photon_iced::saved_line::DISMISS;
use photon_iced::saved_line::OPEN;
use photon_iced::saved_line::SHOW;
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::{DELETE_TITLE, TimelineMsg};
use support::keyboard::{self, Keyboard};
use support::{click, client, message_from_bob, room, send, shows};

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

/// Bob's message `id` with `content` in place of text.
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
            width: Some(32),
            height: Some(16),
            moves: name == "wave.gif",
        },
    )
}

/// `item` as this account's own, sent: one it may delete.
fn own(mut item: TimelineItem) -> TimelineItem {
    if let ItemBody::Event(event) = &mut item.body {
        event.send_state = Some(photon_client::SendState::Sent);
    }
    item
}

fn file(id: &str, name: &str, mxc: &str) -> TimelineItem {
    from_bob(
        id,
        ItemContent::File {
            name: name.to_owned(),
            caption: None,
            size: Some(3),
            media: Media::plain(mxc),
        },
    )
}

/// Signed in, with General open on two pictures and a file; only the cat and the notes are
/// on the server. Random shows the same cat.
fn opened() -> Shell<FakeCore> {
    opened_with().0
}

/// [`opened`], and the client behind it.
fn opened_with() -> (Shell<FakeCore>, FakeClient) {
    let (shell, client, _port) = opened_with_port();
    (shell, client)
}

/// [`opened`], with the client and the port behind it, so a test can deliver new messages.
fn opened_with_port() -> (Shell<FakeCore>, FakeClient, FakePort) {
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![
                picture("p1", "cat.png", CAT),
                own(picture("p2", "dog.png", DOG)),
                file("f1", "notes.txt", NOTES),
            ],
        )
        .with_room(room(RANDOM, "Random"), vec![picture("r1", "cat.png", CAT)]);
    client.set_media(CAT, png(32, 16));
    client.set_media(NOTES, b"one".to_vec());
    let (mut shell, port) = support::shell_with_port(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    // The messages in view ask for their pictures.
    support::draw(&mut shell);
    (shell, client, port)
}

fn shown(shell: &mut Shell<FakeCore>, key: &str, size: PictureSize) -> Option<Shown> {
    shell.gui().pictures().get(&MediaKey::new(key), size).cloned()
}

/// Files go to a fresh folder, and opening one only records it.
fn downloads(shell: &Shell<FakeCore>) -> (tempfile::TempDir, Arc<Mutex<Vec<PathBuf>>>) {
    let folder = tempfile::tempdir().expect("temp dir");
    let opened = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&opened);
    shell.core().use_downloads(
        Some(folder.path().to_owned()),
        Arc::new(move |path| {
            record.lock().expect("opened lock").push(path.to_owned());
            Ok(())
        }),
    );
    (folder, opened)
}

fn press(key: Key, modifiers: Modifiers) -> Option<Message> {
    viewer_key(Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn a_message_picture_shows_as_its_thumbnail() {
    let mut shell = opened();
    assert!(
        matches!(
            shown(&mut shell, CAT, PictureSize::Thumbnail),
            Some(Shown::Ready {
                width: 32,
                height: 16,
                ..
            })
        ),
        "the cat's thumbnail was not loaded"
    );
    assert!(shows(&shell, "cat.png"), "the picture's name is not shown");
    assert!(
        shows(&shell, "Image not available"),
        "the dog, which the server lacks, does not say it is unavailable"
    );
    assert!(
        shown(&mut shell, NOTES, PictureSize::Thumbnail).is_none(),
        "a file was fetched as a picture"
    );
    assert!(
        shown(&mut shell, CAT, PictureSize::Full).is_none(),
        "the full-size picture was fetched before the viewer opened"
    );
}

fn thumbnail(shell: &mut Shell<FakeCore>) -> bool {
    shown(shell, CAT, PictureSize::Thumbnail).is_some()
}

#[test]
fn one_picture_can_be_hidden_from_its_menu_and_shown_again() {
    let mut shell = opened();
    send(
        &mut shell,
        Message::Timeline(TimelineMsg::ToggleMenu(Arc::from("p1"))),
    );
    click(&mut shell, HIDE);
    assert!(!thumbnail(&mut shell), "it is still held");
    assert!(shows(&shell, "Show cat.png"), "nothing brings it back");
    assert!(!shows(&shell, HIDE), "the menu stayed open");
    assert!(!shows(&shell, "Show dog.png"));
    click(&mut shell, "Show cat.png");
    assert!(thumbnail(&mut shell), "it did not come back");
}

#[test]
fn pressing_a_picture_opens_the_viewer_on_its_full_size() {
    let mut shell = opened();
    click(&mut shell, "cat.png");
    assert!(shows(&shell, "1 of 2"), "the viewer did not open on the cat");
    assert!(shows(&shell, "100%"), "the viewer does not open fitted");
    assert!(
        matches!(
            shown(&mut shell, CAT, PictureSize::Full),
            Some(Shown::Ready { .. })
        ),
        "the full-size picture was not loaded"
    );

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "1 of 2"), "Escape did not close the viewer");
    assert!(
        shown(&mut shell, CAT, PictureSize::Full).is_none(),
        "the full-size picture is still held after closing"
    );
}

#[test]
fn the_viewers_buttons_fit_on_a_phone() {
    const PHONE: iced::Size = iced::Size::new(411.0, 914.0);
    let mut shell = opened();
    click(&mut shell, "cat.png");
    let mut ui = iced_test::Simulator::with_size(iced::Settings::default(), PHONE, shell.view());
    for button in [ZOOM_OUT, ZOOM_IN, FIT, CLOSE] {
        let at = ui.find(button).expect(button).bounds();
        assert!(
            at.x >= 0.0 && at.x + at.width <= PHONE.width,
            "{button} is off the screen: {at:?}"
        );
    }
}

#[test]
fn the_viewer_wants_the_small_picture_of_a_message_out_of_view() {
    let client = client().with_room(room(GENERAL, "General"), vec![picture("p1", "cat.png", CAT)]);
    client.set_media(CAT, png(32, 16));
    let mut shell = support::shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!thumbnail(&mut shell), "it was fetched before its message was drawn");
    let open = ViewerMsg::Open {
        key: Arc::from(CAT),
        name: Arc::from("cat.png"),
    };
    send(&mut shell, Message::Viewer(open));
    assert!(thumbnail(&mut shell), "nothing shows until the full size has come");
    send(&mut shell, Message::Viewer(ViewerMsg::Close));
    assert!(!thumbnail(&mut shell), "it is still held");
}

#[test]
fn the_bar_zooms_between_fitted_and_sixteen_times() {
    let mut shell = opened();
    click(&mut shell, "cat.png");
    click(&mut shell, ZOOM_OUT);
    assert!(shows(&shell, "100%"), "zooming out went past fitted");
    click(&mut shell, ZOOM_IN);
    assert!(shows(&shell, "125%"), "+ did not zoom in one step");
    for _ in 0..20 {
        send(&mut shell, Message::Viewer(ViewerMsg::ZoomIn));
    }
    assert!(shows(&shell, "1600%"), "zooming in went past sixteen times");
    click(&mut shell, ZOOM_OUT);
    assert!(shows(&shell, "1280%"), "− did not zoom out one step");
    click(&mut shell, FIT);
    assert!(shows(&shell, "100%"), "Fit did not go back to fitted");
}

#[test]
fn ctrl_and_the_wheel_over_the_picture_zoom_it() {
    let mut shell = opened();
    click(&mut shell, "cat.png");
    for (y, shown) in [(1.0, "125%"), (2.0, "195%"), (-3.0, "100%"), (-1.0, "100%")] {
        let mut ui = simulator(shell.view());
        ui.point_at(iced::Point::new(512.0, 400.0));
        let delta = ScrollDelta::Lines { x: 0.0, y };
        ui.simulate([
            iced::Event::Keyboard(Event::ModifiersChanged(Modifiers::CTRL)),
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta }),
        ]);
        let turned: Vec<Message> = ui.into_messages().collect();
        for message in turned {
            send(&mut shell, message);
        }
        assert!(shows(&shell, shown), "{y} notches did not zoom to {shown}");
    }
}

#[test]
fn the_arrows_step_through_the_rooms_pictures() {
    let mut shell = opened();
    click(&mut shell, "cat.png");
    assert!(!shows(&shell, PREVIOUS), "the first picture offers a previous one");
    click(&mut shell, ZOOM_IN);
    click(&mut shell, NEXT);
    assert!(shows(&shell, "2 of 2"), "› did not step to the dog");
    assert!(shows(&shell, "100%"), "a new picture does not open fitted");
    assert!(!shows(&shell, NEXT), "the last picture offers a next one");
    send(&mut shell, Message::Viewer(ViewerMsg::Step(Step::Next)));
    assert!(shows(&shell, "2 of 2"), "stepping past the end moved");
    click(&mut shell, PREVIOUS);
    assert!(shows(&shell, "1 of 2"), "‹ did not step back to the cat");
}

#[test]
fn the_viewer_closes_with_its_button_and_on_another_room() {
    let mut shell = opened();
    click(&mut shell, "cat.png");
    click(&mut shell, CLOSE);
    assert!(!shows(&shell, "1 of 2"), "✕ did not close the viewer");

    click(&mut shell, "cat.png");
    send(&mut shell, Message::OpenRoom(photon_api::RoomId::new(RANDOM)));
    send(&mut shell, Message::CoreChanged);
    assert!(
        !shows(&shell, "1 of 1"),
        "the viewer stayed open in another room, though it shows the same picture"
    );
}

#[test]
fn the_viewer_stays_open_as_messages_arrive_and_closes_when_its_picture_goes() {
    let (mut shell, _client, port) = opened_with_port();
    click(&mut shell, "dog.png");
    assert!(
        !shows(&shell, photon_iced::image_viewer::LOADING),
        "a picture that failed still says it is loading"
    );
    port.deliver(GENERAL, message_from_bob("m9", "nice dog"));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "2 of 2"), "a new message closed the viewer");
    // The card covers the timeline, so look at the message behind it once it is shut.
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(shows(&shell, "nice dog"), "the new message did not arrive");

    // Ask to delete the dog, then look at it again while the delete goes through.
    send(
        &mut shell,
        Message::Timeline(TimelineMsg::ToggleMenu(Arc::from("p2"))),
    );
    click(&mut shell, "Delete");
    assert!(shows(&shell, DELETE_TITLE), "no delete card");
    send(
        &mut shell,
        Message::Viewer(ViewerMsg::Open {
            key: Arc::from(DOG),
            name: Arc::from("dog.png"),
        }),
    );
    send(&mut shell, Message::Timeline(TimelineMsg::ConfirmDelete));
    send(&mut shell, Message::CoreChanged);
    assert!(
        !shows(&shell, "2 of 2") && !shows(&shell, "1 of 1"),
        "the viewer stayed open on a deleted picture"
    );
}

#[test]
fn the_viewer_keys_zoom_step_and_save() {
    let none = Modifiers::empty();
    let viewer = |message| Some(Message::Viewer(message));
    assert_eq!(press(Key::Character("+".into()), none), viewer(ViewerMsg::ZoomIn));
    assert_eq!(press(Key::Character("=".into()), none), viewer(ViewerMsg::ZoomIn));
    assert_eq!(press(Key::Character("-".into()), none), viewer(ViewerMsg::ZoomOut));
    assert_eq!(
        press(Key::Character("\u{2212}".into()), none),
        viewer(ViewerMsg::ZoomOut)
    );
    assert_eq!(press(Key::Character("0".into()), none), viewer(ViewerMsg::Fit));
    assert_eq!(
        press(Key::Named(Named::ArrowLeft), none),
        viewer(ViewerMsg::Step(Step::Previous))
    );
    assert_eq!(
        press(Key::Named(Named::ArrowRight), none),
        viewer(ViewerMsg::Step(Step::Next))
    );
    assert_eq!(
        press(Key::Character("s".into()), Modifiers::CTRL),
        viewer(ViewerMsg::Save)
    );
    assert_eq!(press(Key::Character("s".into()), none), None);
    assert_eq!(press(Key::Named(Named::Escape), none), None);
}

#[test]
fn tab_reaches_a_picture_and_the_viewers_buttons() {
    let mut shell = opened();
    let mut keys = Keyboard::new();
    let mut opened = false;
    // The room's own buttons come first.
    for _ in 0..32 {
        let _ = keys.press(shell.view(), keyboard::Key::Tab);
        let pressed = keys.press(shell.view(), keyboard::Key::Enter);
        if pressed
            .iter()
            .any(|m| matches!(m, Message::Viewer(ViewerMsg::Open { .. })))
        {
            opened = true;
            for message in pressed {
                send(&mut shell, message);
            }
            break;
        }
    }
    assert!(opened, "Tab never reached a picture");

    let mut keys = Keyboard::new();
    let mut zoomed = false;
    for _ in 0..8 {
        let _ = keys.press(shell.view(), keyboard::Key::Tab);
        let pressed = keys.press(shell.view(), keyboard::Key::Space);
        if pressed.contains(&Message::Viewer(ViewerMsg::ZoomIn)) {
            zoomed = true;
            break;
        }
    }
    assert!(zoomed, "Tab never reached the viewer's + button");
}

#[test]
fn a_file_on_its_way_down_says_how_much_of_it_is_here() {
    let (mut shell, client) = opened_with();
    let (_folder, _) = downloads(&shell);
    client.stop_downloads_halfway(true);
    let save = shell.update(Message::Files(FilesMsg::Save {
        key: MediaKey::new(NOTES),
        name: Arc::from("notes.txt"),
        open: false,
    }));
    let mut work = task::into_stream(save).expect("the download");
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let stopped = runtime.block_on(async {
        let wait = std::time::Duration::from_millis(50);
        tokio::time::timeout(wait, work.next()).await.is_err()
    });
    assert!(stopped, "the download did not stop halfway");
    assert!(shows(&shell, "Saving notes.txt… 33% of 3 B"));
    drop(work);
    assert!(
        !shows(&shell, "Saving notes.txt… 33% of 3 B"),
        "a download that was given up is still listed"
    );
}

#[test]
fn a_file_on_its_way_up_says_how_much_of_it_has_gone() {
    let mut item = own(file("up", "large.bin", NOTES));
    if let ItemBody::Event(event) = &mut item.body {
        event.send_state = Some(photon_client::SendState::Uploading { percent: 42 });
    }
    let client = client().with_room(room(GENERAL, "General"), vec![item]);
    let mut shell = support::shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "uploading 42%"));
}

#[test]
fn save_in_the_viewer_saves_the_picture_to_downloads() {
    let mut shell = opened();
    let (folder, _) = downloads(&shell);
    click(&mut shell, "cat.png");
    click(&mut shell, "Save");
    assert!(
        shows(&shell, "Saved cat.png to Downloads."),
        "the save did not say it was done"
    );
    assert_eq!(
        std::fs::read(folder.path().join("cat.png")).expect("the saved picture"),
        png(32, 16)
    );
}

#[test]
fn the_action_bar_saves_and_opens_a_messages_file() {
    let mut shell = opened();
    let (folder, opened) = downloads(&shell);
    send(
        &mut shell,
        Message::Timeline(TimelineMsg::ToggleMenu(Arc::from("f1"))),
    );
    click(&mut shell, "Save");
    assert!(
        shows(&shell, "Saved notes.txt to Downloads."),
        "Save did not say it was done"
    );
    assert_eq!(
        std::fs::read(folder.path().join("notes.txt")).expect("the saved file"),
        b"one"
    );

    // The bar stays open after Save.
    click(&mut shell, "Open");
    assert!(shows(&shell, "Opened notes (1).txt."), "Open did not say it opened");
    assert_eq!(
        opened.lock().expect("opened lock").as_slice(),
        [folder.path().join("notes (1).txt")]
    );
}

#[test]
fn a_saved_file_can_be_opened_or_shown_in_its_folder_from_the_line_that_says_so() {
    let mut shell = opened();
    let (folder, opened) = downloads(&shell);
    let shown = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&shown);
    shell.core().use_file_shower(Arc::new(move |path| {
        record.lock().expect("shown lock").push(path.to_owned());
        Ok(())
    }));
    assert!(!shows(&shell, SHOW), "there is nothing to show yet");
    click(&mut shell, "cat.png");
    click(&mut shell, "Save");
    send(&mut shell, Message::Viewer(ViewerMsg::Close));

    let cat = folder.path().join("cat.png");
    click(&mut shell, SHOW);
    assert_eq!(*shown.lock().expect("shown lock"), std::slice::from_ref(&cat));
    assert!(shows(&shell, "Saved cat.png to Downloads."), "the line went away");
    click(&mut shell, OPEN);
    assert_eq!(*opened.lock().expect("opened lock"), [cat]);
    assert!(shows(&shell, "Opened cat.png."), "it does not say it opened");
    click(&mut shell, DISMISS);
    assert!(!shows(&shell, "Opened cat.png."), "the line stayed");
}

#[test]
fn a_folder_that_does_not_open_says_so_and_a_failed_save_offers_no_file() {
    let mut shell = opened();
    let (_folder, _opened) = downloads(&shell);
    shell
        .core()
        .use_file_shower(Arc::new(|_| Err(std::io::Error::other("no file manager"))));
    click(&mut shell, "cat.png");
    click(&mut shell, "Save");
    click(&mut shell, SHOW);
    let line = "cat.png is in Downloads, but the folder couldn't be opened: no file manager";
    assert!(shows(&shell, line), "a folder that does not open says nothing");
    // The dog is not on the server.
    click(&mut shell, NEXT);
    click(&mut shell, "Save");
    assert!(!shows(&shell, SHOW), "a failed save offers the file before it");
    assert!(shows(&shell, DISMISS), "a failed save cannot be put away");
}

#[test]
fn a_file_the_browser_took_is_not_offered_to_open_or_show() {
    let mut shell = opened();
    shell.core().use_hand_over(Arc::new(|_, _| Ok(())));
    click(&mut shell, "cat.png");
    click(&mut shell, "Save");
    send(&mut shell, Message::Viewer(ViewerMsg::Close));
    assert!(shows(&shell, "Saved cat.png to Downloads."));
    assert!(!shows(&shell, OPEN) && !shows(&shell, SHOW));
    assert!(shows(&shell, DISMISS), "the line cannot be put away");
}

#[test]
fn saving_where_there_is_no_downloads_folder_says_so() {
    let mut shell = opened();
    click(&mut shell, "cat.png");
    click(&mut shell, "Save");
    assert!(
        shows(&shell, "Saving files isn't available here yet."),
        "a save with no folder did not say why"
    );
}

/// Two frames, black then red.
fn gif(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
    for red in [0, 255] {
        let frame = image::RgbaImage::from_pixel(width, height, image::Rgba([red, 0, 0, 255]));
        encoder
            .encode_frame(image::Frame::new(frame))
            .expect("encode test gif");
    }
    drop(encoder);
    bytes
}

#[test]
fn an_animated_picture_plays_only_while_it_is_pointed_at_or_viewed() {
    const WAVE: &str = "mxc://example.org/wave";
    let client = client().with_room(
        room(GENERAL, "General"),
        vec![picture("w1", "wave.gif", WAVE)],
    );
    client.set_media(WAVE, gif(32, 16));
    let mut shell = support::shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    let held = |shell: &mut Shell<FakeCore>| shown(shell, WAVE, PictureSize::Moving).is_some();
    let plays = |shell: &mut Shell<FakeCore>| {
        send(shell, Message::CoreChanged);
        matches!(
            shown(shell, WAVE, PictureSize::Moving),
            Some(Shown::Moving { .. })
        )
    };
    assert!(shows(&shell, "▶ wave.gif"));
    assert!(!plays(&mut shell), "it plays with nobody looking");

    let row: Arc<str> = Arc::from("w1");
    let hover = Message::Timeline(TimelineMsg::Hover(Arc::clone(&row)));
    send(&mut shell, hover);
    assert!(held(&mut shell), "its frames wait for something else to happen");
    assert!(plays(&mut shell), "it does not play under the pointer");
    send(&mut shell, Message::Timeline(TimelineMsg::Unhover(row)));
    assert!(!held(&mut shell), "it plays on after the pointer left");

    let open = ViewerMsg::Open {
        key: Arc::from(WAVE),
        name: Arc::from("wave.gif"),
    };
    send(&mut shell, Message::Viewer(open));
    assert!(held(&mut shell), "the viewer's frames wait for something else to happen");
    assert!(plays(&mut shell), "it does not play in the viewer");
    send(&mut shell, Message::Viewer(ViewerMsg::Close));
    assert!(!held(&mut shell), "it plays on after the viewer closed");
}

#[test]
fn an_animated_sticker_plays_once_it_is_in_view() {
    const DANCE: &str = "mxc://example.org/dance";
    let sticker = ItemContent::Sticker {
        body: "dance".to_owned(),
        media: photon_client::Media::plain(DANCE),
        moves: true,
    };
    let client = client().with_room(room(GENERAL, "General"), vec![from_bob("s1", sticker)]);
    client.set_media(DANCE, gif(32, 32));
    let mut shell = support::shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shown(&mut shell, DANCE, PictureSize::Sticker).is_none());
    assert!(shows(&shell, "dance"), "its name shows until it has come");

    support::draw(&mut shell);
    send(&mut shell, Message::CoreChanged);
    let playing = shown(&mut shell, DANCE, PictureSize::Sticker);
    assert!(matches!(playing, Some(Shown::Moving { .. })), "{playing:?}");
}

#[test]
fn a_sticker_too_large_opens_from_its_name() {
    const WALL: &str = "mxc://example.org/wall";
    let sticker = ItemContent::Sticker {
        body: "wall".to_owned(),
        media: photon_client::Media::plain(WALL),
        moves: false,
    };
    let client = client().with_room(room(GENERAL, "General"), vec![from_bob("s1", sticker)]);
    client.set_media(WALL, png(2049, 1));
    let mut shell = support::shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    support::draw(&mut shell);
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, "wall");
    assert!(shown(&mut shell, WALL, PictureSize::Full).is_some());
}
