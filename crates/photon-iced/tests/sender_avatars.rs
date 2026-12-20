//! Each message shows its sender's picture beside their name once it has loaded, and their
//! initial until then (spec 017 T034c, row 36).
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;

use elementium_client::{ItemBody, Media, TimelineItem};
use photon_api::media::{MediaKey, PictureSize};
use photon_iced::media::Shown;
use photon_iced::shell::Message;
use support::{click, client, message_from_bob, room, send, shows};

const GENERAL: &str = "!general:example.org";
const FACE: &str = "mxc://example.org/bob";

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 120, 220, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

/// Bob's message, with his picture on his profile.
fn pictured(id: &str) -> TimelineItem {
    let mut item = message_from_bob(id, "lunch?");
    if let ItemBody::Event(event) = &mut item.body {
        event.sender.avatar = Some(Media::plain(FACE));
    }
    item
}

#[test]
fn a_senders_picture_takes_the_place_of_their_initial_once_loaded() {
    let client = client().with_room(room(GENERAL, "General"), vec![pictured("m1")]);
    let (mut shell, _port) = support::shell_with_port(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, "B"),
        "no initial while the picture is missing"
    );

    client.set_media(FACE, png());
    let mut shell = {
        let (mut shell, _port) = support::shell_with_port(client);
        support::sign_in(&mut shell);
        send(&mut shell, Message::CoreChanged);
        click(&mut shell, "General");
        send(&mut shell, Message::CoreChanged);
        shell
    };
    assert!(
        matches!(
            shell
                .gui()
                .pictures()
                .get(&MediaKey::new(FACE), PictureSize::Avatar),
            Some(Shown::Ready { .. })
        ),
        "Bob's picture was not loaded at avatar size"
    );
    assert!(
        !shows(&shell, "B"),
        "the initial shows over a loaded picture"
    );
}
