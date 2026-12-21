//! Rooms show their picture in the list once it has loaded, and their initial until then
//! (spec 017 T096, row 12).
#![allow(clippy::expect_used)]

mod support;

use std::io::Cursor;

use elementium_client::Media;
use photon_api::media::{MediaKey, PictureSize};
use photon_iced::media::Shown;
use photon_iced::shell::Message;
use support::{client, room, send, settle_hides, shows};

const GENERAL: &str = "!general:example.org";
const FACE: &str = "mxc://example.org/general";

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 120, 220, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

#[test]
fn a_rooms_picture_takes_the_place_of_its_initial_once_loaded() {
    let mut general = room(GENERAL, "General");
    general.avatar = Some(Media::plain(FACE));
    let client = client().with_room(general, Vec::new());
    let (mut shell, _port) = support::shell_with_port(client.clone());
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    assert!(
        shows(&shell, "G"),
        "no initial while the picture is missing"
    );

    client.set_media(FACE, png());
    let (mut shell, _port) = support::shell_with_port(client);
    support::sign_in(&mut shell);
    // The picture decodes off the window's thread.
    settle_hides(&mut shell, "G");
    assert!(
        matches!(
            shell
                .gui()
                .pictures()
                .get(&MediaKey::new(FACE), PictureSize::Avatar),
            Some(Shown::Ready { .. })
        ),
        "the room's picture was not loaded at avatar size"
    );
    assert!(shows(&shell, "General"));
}
