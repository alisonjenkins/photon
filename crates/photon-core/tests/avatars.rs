//! Which avatars are wanted, and how a picture is decoded within its limits, with no GUI.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

use std::io::Cursor;

use elementium_client::fake::FakeClient;
use elementium_client::{Media, MediaSize};
use photon_api::rooms::{CallPerson, RoomRow};
use photon_api::{RoomId, UserId};
use photon_core::FakePort;
use photon_core::avatars::{AvatarBook, AvatarState, wanted};
use photon_core::client_port::MessagesPort;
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

const SIDE: u32 = 96;

/// Fetch and decode what the book asked for, as a GUI does, and settle each picture.
fn load(book: &mut AvatarBook, port: &FakePort, asked: Vec<Media>) {
    for media in asked {
        let key = media.key().to_owned();
        let fetched = block_on(port.fetch_media(media, MediaSize::Square { side: SIDE }));
        let ok = fetched.is_ok_and(|bytes| decode_within(&bytes, SIDE).is_ok());
        book.settle(&key, ok);
    }
}

/// A client signed in, as the media fetch needs.
fn signed_in_client() -> FakeClient {
    let client = FakeClient::new().with_account("@me:x", "pw");
    block_on(client.sign_in_with_password("@me:x", "pw")).expect("sign in");
    client
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

#[test]
fn a_fetched_picture_becomes_ready_once() {
    let client = signed_in_client();
    client.set_media("mxc://x/face", png(400, 400));
    let port = FakePort::new(client);
    let mut book = AvatarBook::new();
    let wanted = [Media::plain("mxc://x/face")];

    let asked = book.sync(&wanted);
    assert_eq!(asked.len(), 1);
    assert_eq!(book.state("mxc://x/face"), Some(AvatarState::Loading));
    load(&mut book, &port, asked);
    assert_eq!(book.state("mxc://x/face"), Some(AvatarState::Ready));
    assert!(book.sync(&wanted).is_empty());
}

#[test]
fn a_missing_avatar_fails_without_asking_again() {
    let port = FakePort::new(signed_in_client());
    let mut book = AvatarBook::new();
    let wanted = [Media::plain("mxc://x/gone")];

    let asked = book.sync(&wanted);
    load(&mut book, &port, asked);
    assert_eq!(book.state("mxc://x/gone"), Some(AvatarState::Failed));
    for _ in 0..20 {
        assert!(
            book.sync(&wanted).is_empty(),
            "asked for a failed picture again"
        );
    }
    assert_eq!(book.state("mxc://x/gone"), Some(AvatarState::Failed));
}

#[test]
fn an_avatar_that_cannot_be_read_fails_so_the_initial_stays() {
    let client = signed_in_client();
    client.set_media("mxc://x/broken", b"not a picture".to_vec());
    let port = FakePort::new(client);
    let mut book = AvatarBook::new();

    let asked = book.sync(&[Media::plain("mxc://x/broken")]);
    load(&mut book, &port, asked);
    assert_eq!(book.state("mxc://x/broken"), Some(AvatarState::Failed));
}

#[test]
fn a_picture_that_leaves_the_list_is_dropped_and_its_late_answer_ignored() {
    let mut book = AvatarBook::new();
    let face = Media::plain("mxc://x/face");
    book.sync(std::slice::from_ref(&face));
    assert!(book.sync(&[]).is_empty());
    assert!(book.is_empty());
    assert!(!book.settle(face.key(), true), "a stale answer was taken");
    assert_eq!(book.state(face.key()), None);
}

#[test]
fn a_new_book_is_empty_and_counts_the_pictures_it_holds() {
    let mut book = AvatarBook::new();
    assert!(book.is_empty());
    assert_eq!(book.len(), 0);
    let asked = book.sync(&[Media::plain("mxc://x/a"), Media::plain("mxc://x/b")]);
    assert_eq!(asked.len(), 2);
    assert!(!book.is_empty());
    assert_eq!(book.len(), 2);
}
