//! Which avatars are wanted, and how a picture is decoded within its limits, with no GUI.
#![allow(clippy::expect_used)]

use std::io::Cursor;

use elementium_client::Media;
use photon_api::rooms::{CallPerson, RoomRow};
use photon_api::{RoomId, UserId};
use photon_core::avatars::wanted;
use photon_core::picture::{decode_bounded, decode_within};

fn room(id: &str, avatar: Option<&str>) -> RoomRow {
    RoomRow {
        avatar: avatar.map(Into::into),
        ..RoomRow::new(RoomId::new(id), id)
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(width, height, image::Rgba([40, 120, 220, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

#[test]
fn listed_rooms_their_callers_and_shown_senders_are_wanted_once_each() {
    let rooms = [
        room("!a:x", Some("mxc://x/room")),
        room("!b:x", None),
        room("!c:x", Some("mxc://x/alice")),
        RoomRow {
            call: [CallPerson {
                user: UserId::new("@carol:x"),
                name: "carol".into(),
                avatar: Some("mxc://x/carol".into()),
            }]
            .into(),
            ..room("!d:x", Some("mxc://x/room"))
        },
    ];
    let senders = [
        Some(Media::plain("mxc://x/alice")),
        None,
        Some(Media::plain("mxc://x/bob")),
        Some(Media::plain("mxc://x/bob")),
    ];
    let wanted = wanted(&rooms, senders.into_iter().flatten());
    let keys: Vec<&str> = wanted.iter().map(Media::key).collect();
    assert_eq!(
        keys,
        [
            "mxc://x/room",
            "mxc://x/alice",
            "mxc://x/carol",
            "mxc://x/bob"
        ]
    );
}

#[test]
fn a_small_picture_keeps_its_size() {
    let image = decode_within(&png(40, 30), 1024).expect("decodes");
    assert_eq!((image.width(), image.height()), (40, 30));
}

#[test]
fn a_large_picture_shrinks_to_the_longest_side_keeping_its_shape() {
    let image = decode_within(&png(2048, 1024), 1024).expect("decodes");
    assert_eq!((image.width(), image.height()), (1024, 512));
}

#[test]
fn a_bounded_decode_keeps_more_detail_but_refuses_more_memory_than_allowed() {
    let image = decode_bounded(&png(2048, 1024), 4096, 64 * 1024 * 1024).expect("decodes");
    assert_eq!((image.width(), image.height()), (2048, 1024));
    assert!(decode_bounded(&png(2048, 1024), 4096, 1024).is_err());
}

#[test]
fn bytes_that_are_not_a_picture_fail() {
    assert!(decode_within(b"not a picture", 1024).is_err());
}
