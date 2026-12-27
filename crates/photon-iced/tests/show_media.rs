//! Covering pictures until they are pressed, in the iced window (spec 021 S9), over the real
//! core and its in-memory back-end.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::io::Cursor;

use photon_api::media::{MediaKey, PictureSize};
use photon_api::room_files::{RoomFile, RoomFilesState, RoomFilesVm};
use photon_api::settings::{Control, Edit, SettingsApi};
use photon_api::show_media::ShowMediaApi;
use photon_api::timeline::Attachment;
use photon_api::{EventId, RoomId, UserId};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{ItemBody, ItemContent, LinkedPage, Media, ShowMedia, TimelineItem};
use photon_core::FakeCore;
use photon_iced::hidden_pictures::HIDE;
use photon_iced::image_viewer::{Step, ViewerArea, ViewerMsg};
use photon_iced::room_files::{FILES, UNCOVER};
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::TimelineMsg;
use support::{click, client, message_from_bob, room, send, shell, shows};

/// The button in the covered picture's place.
const SHOW_PICTURE: &str = "Show cat.png";
const CAT: &str = "mxc://example.org/cat";
const PRIVATE: usize = 1;

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(32, 16, image::Rgba([40, 120, 220, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

fn cat(sender: &str) -> TimelineItem {
    let mut item = message_from_bob("p1", "");
    if let ItemBody::Event(event) = &mut item.body {
        sender.clone_into(&mut event.sender.user_id);
        event.content = ItemContent::Image {
            body: "cat.png".to_owned(),
            media: Media::plain(CAT),
            width: Some(32),
            height: Some(16),
            moves: false,
        };
    }
    item
}

/// An account that chose `choice`, with `sender`'s picture in a room that is `public` or not.
fn account(choice: ShowMedia, public: bool, sender: &str) -> FakeClient {
    let mut general = room("!general:example.org", "General");
    general.public = public;
    let client = client()
        .with_room(general, vec![cat(sender)])
        .with_show_media(choice);
    client.set_media(CAT, png());
    client
}

/// Signed in, with the room open.
fn opened(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    shell
}

/// Whether the messages in view had their picture fetched.
fn fetched(shell: &mut Shell<FakeCore>) -> bool {
    support::draw(shell);
    let cat = MediaKey::new(CAT);
    let sizes = [
        PictureSize::Avatar,
        PictureSize::Thumbnail,
        PictureSize::Full,
        PictureSize::Moving,
        PictureSize::Sticker,
    ];
    sizes
        .into_iter()
        .any(|size| shell.gui().pictures().get(&cat, size).is_some())
}

fn choose(shell: &mut Shell<FakeCore>, at: usize) {
    let edit = SettingsMsg::Edit {
        page: "privacy",
        row: "show-media",
        edit: Edit::Choose(at),
    };
    send(shell, Message::Settings(edit));
}

/// The choice's control and the line under it.
fn row(shell: &Shell<FakeCore>) -> (Control, String) {
    let settings = shell.core().settings().snapshot();
    let page = settings.pages.iter().find(|page| page.info.id == "privacy");
    let rows = page.map(|page| page.rows.as_slice()).unwrap_or_default();
    let row = rows.iter().find(|row| row.id == "show-media");
    let row = row.unwrap_or_else(|| panic!("the privacy page has no choice of pictures"));
    (row.control.clone(), row.hint.clone().unwrap_or_default())
}

fn picked(shell: &Shell<FakeCore>) -> usize {
    match row(shell).0 {
        Control::Choice { selected, .. } => selected,
        other => panic!("not a choice: {other:?}"),
    }
}

const BOB: &str = "@bob:example.org";

#[test]
fn a_covered_picture_is_not_fetched_until_it_is_pressed() {
    let mut shell = opened(account(ShowMedia::Never, false, BOB));
    assert!(shows(&shell, SHOW_PICTURE), "the picture is not covered");
    assert!(!fetched(&mut shell), "a covered picture was fetched");

    click(&mut shell, SHOW_PICTURE);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, SHOW_PICTURE), "the picture is still covered");
    assert!(fetched(&mut shell), "the uncovered picture was not fetched");
}

#[test]
fn the_files_page_covers_the_same_pictures() {
    let mut shell = opened(account(ShowMedia::Never, false, BOB));
    click(&mut shell, FILES);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, UNCOVER), "the listed picture is not covered");
    assert!(!fetched(&mut shell), "a covered picture was fetched");

    click(&mut shell, UNCOVER);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, UNCOVER), "the picture is still covered");
    assert!(fetched(&mut shell), "the uncovered picture was not fetched");
}

#[test]
fn the_viewer_steps_past_the_covered_pictures_of_the_files_page() {
    let file = |name: &str, sender: &str| RoomFile {
        event: EventId::new(format!("${name}")),
        sender: sender.into(),
        sender_id: UserId::new(sender),
        when: "Today, 09:05".into(),
        attachment: Attachment::Image {
            name: name.into(),
            key: name.into(),
            width: None,
            height: None,
            moves: false,
        },
        trust: None,
    };
    let page = RoomFilesVm {
        room: RoomId::new("!general:example.org"),
        files: vec![file("new", "@alice:example.org"), file("old", BOB)].into(),
        state: RoomFilesState::All,
    };
    let mut viewer = ViewerArea::new(|_| "");
    viewer.show_files(Some(&page), |file| file.sender_id == UserId::new(BOB));
    let open = ViewerMsg::OpenFile {
        key: "new".into(),
        name: "new".into(),
    };
    assert_eq!(viewer.update(open), None);
    assert_eq!(viewer.update(ViewerMsg::Step(Step::Previous)), None);
    let wanted = viewer.wanted().map(|(key, _)| key);
    assert_eq!(wanted, Some(MediaKey::new("new")));
}

#[test]
fn pointing_at_a_covered_picture_that_moves_does_not_fetch_it() {
    let mut item = cat(BOB);
    if let ItemBody::Event(event) = &mut item.body
        && let ItemContent::Image { moves, .. } = &mut event.content
    {
        *moves = true;
    }
    let row = item.id.as_str().into();
    let general = room("!general:example.org", "General");
    let client = client()
        .with_room(general, vec![item])
        .with_show_media(ShowMedia::Never);
    client.set_media(CAT, png());
    let mut shell = opened(client);
    send(&mut shell, Message::Timeline(TimelineMsg::Hover(row)));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, SHOW_PICTURE), "the picture is not covered");
    assert!(!fetched(&mut shell), "pointing at the picture fetched it");
}

#[test]
fn a_sticker_is_covered_like_a_picture() {
    let mut item = cat(BOB);
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::Sticker {
            moves: true,
            body: "Waving cat".to_owned(),
            media: Media::plain(CAT),
        };
    }
    let general = room("!general:example.org", "General");
    let client = client()
        .with_room(general, vec![item])
        .with_show_media(ShowMedia::Never);
    client.set_media(CAT, png());
    let mut shell = opened(client);
    assert!(shows(&shell, "Show Waving cat"), "nothing says what it is");
    support::draw(&mut shell);
    assert!(!fetched(&mut shell), "a covered sticker was fetched");

    click(&mut shell, "Show Waving cat");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Show Waving cat"), "the sticker is still covered");
    support::draw(&mut shell);
    assert!(fetched(&mut shell), "the uncovered sticker was not fetched");
}

#[test]
fn private_rooms_only_covers_the_pictures_of_a_public_room() {
    for public in [true, false] {
        let mut shell = opened(account(ShowMedia::Private, public, BOB));
        assert_eq!(shows(&shell, SHOW_PICTURE), public);
        assert_eq!(fetched(&mut shell), !public);
    }
}

#[test]
fn my_own_pictures_are_never_covered() {
    let shell = opened(account(ShowMedia::Never, true, "@alice:example.org"));
    assert!(!shows(&shell, SHOW_PICTURE));
}

#[test]
fn the_settings_change_which_pictures_show() {
    let mut shell = opened(account(ShowMedia::Always, true, BOB));
    assert!(!shows(&shell, SHOW_PICTURE));
    assert_eq!(picked(&shell), 0);
    choose(&mut shell, PRIVATE);
    assert_eq!(picked(&shell), PRIVATE);
    assert!(shows(&shell, SHOW_PICTURE), "the choice did not hold");
}

#[test]
fn a_refused_change_goes_back_and_says_why() {
    let client = account(ShowMedia::Always, true, BOB);
    let server = client.clone();
    let mut shell = opened(client);
    server.fail_next(Operation::SetShowMedia, "no");
    choose(&mut shell, PRIVATE);
    assert_eq!(picked(&shell), 0);
    assert!(!shows(&shell, SHOW_PICTURE));
    let hint = row(&shell).1;
    assert!(hint.starts_with("Changing which pictures show failed"), "{hint}");
}

#[test]
fn a_choice_that_could_not_be_read_is_read_again_as_a_room_opens() {
    let client = account(ShowMedia::Always, true, BOB);
    client.fail_next(Operation::ShowMedia, "unreachable");
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    assert_eq!(shell.core().show_media().snapshot().choice, None);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, SHOW_PICTURE));
}

#[test]
fn a_picture_asked_for_can_be_hidden_again() {
    let mut shell = opened(account(ShowMedia::Never, false, BOB));
    click(&mut shell, SHOW_PICTURE);
    send(&mut shell, Message::CoreChanged);
    assert!(fetched(&mut shell));
    let row = cat(BOB).id.as_str().into();
    send(&mut shell, Message::Timeline(TimelineMsg::ToggleMenu(row)));
    click(&mut shell, HIDE);
    assert!(shows(&shell, SHOW_PICTURE), "nothing brings it back");
    assert!(!fetched(&mut shell), "a hidden picture is still held");
    click(&mut shell, SHOW_PICTURE);
    assert!(fetched(&mut shell), "it did not come back");
}

#[test]
fn the_picture_of_a_linked_page_is_covered_too() {
    for choice in [ShowMedia::Never, ShowMedia::Always] {
        let film = "https://example.org/film";
        let general = room("!general:example.org", "General");
        let client = client()
            .with_room(general, vec![message_from_bob("m1", &format!("watch {film}"))])
            .with_show_media(choice);
        client.set_media(CAT, png());
        let page = LinkedPage {
            title: "A film".to_owned(),
            site: None,
            description: None,
            picture: Some(CAT.to_owned()),
        };
        client.set_page(film, page);
        let mut shell = opened(client);
        send(&mut shell, Message::CoreChanged);
        assert!(shows(&shell, "A film"), "the page's card does not show");
        assert_eq!(fetched(&mut shell), choice == ShowMedia::Always, "{choice:?}");
    }
}
