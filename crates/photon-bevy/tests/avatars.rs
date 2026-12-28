//! Room and space pictures, headless, against the client fake: each room's avatar is fetched
//! once and decoded into a small square, a broken one falls back to the initial, and a room
//! that leaves the list lets its picture go.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use photon_bevy::client_bridge::{ClientHandle, SessionControl};
use photon_bevy::client_port::{FakePort, Password, PasswordSignIn};
use photon_bevy::frontend::BevyFrontend;
use photon_bevy::runtime::RuntimePlugin;
use photon_bevy::ui::ChatLogicPlugin;
use photon_bevy::ui::avatars::{AVATAR_SIDE, AvatarCache};
use photon_bevy::ui::media::MediaState;
use photon_client::fake::FakeClient;
use photon_client::{Media, Membership, RoomKind, RoomSummary, UnreadCounts};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const FACE: &str = "mxc://example.org/face";
const BROKEN: &str = "mxc://example.org/broken";

fn room(id: &str, avatar: Option<&str>) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        avatar: avatar.map(Media::plain),
        call: Vec::new(),
        room_id: id.to_owned(),
        display_name: id.to_owned(),
        encrypted: false,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts::default(),
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

fn png(side: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(side, side, image::Rgba([200, 80, 40, 255]))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

fn signed_in(client: FakeClient) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        RuntimePlugin,
        ChatLogicPlugin,
    ))
    .init_asset::<Image>()
    .insert_resource(ClientHandle::new(Arc::new(FakePort::new(client))));
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(PASSWORD.to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(run_until(&mut app, |w| w
        .resource::<BevyFrontend>()
        .shown_rooms()
        .state()
        .loaded));
    app
}

fn state(world: &World, key: &str) -> Option<MediaState> {
    world.resource::<AvatarCache>().get(key).cloned()
}

#[test]
fn a_rooms_avatar_is_fetched_and_shrunk_to_a_small_square() {
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room("!a:example.org", Some(FACE)), vec![])
        .with_room(room("!b:example.org", None), vec![]);
    client.set_media(FACE, png(400));
    let mut app = signed_in(client);

    assert!(run_until(&mut app, |w| matches!(
        state(w, FACE),
        Some(MediaState::Ready(_))
    )));
    let handle = app
        .world()
        .resource::<AvatarCache>()
        .ready(FACE)
        .cloned()
        .expect("ready");
    let image = app
        .world()
        .resource::<Assets<Image>>()
        .get(&handle)
        .expect("stored");
    assert!(image.width() <= AVATAR_SIDE && image.height() <= AVATAR_SIDE);
    assert_eq!(app.world().resource::<AvatarCache>().len(), 1);
}

#[test]
fn an_avatar_that_cannot_be_read_fails_so_the_initial_stays() {
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room("!a:example.org", Some(BROKEN)), vec![]);
    client.set_media(BROKEN, b"not a picture".to_vec());
    let mut app = signed_in(client);

    assert!(run_until(&mut app, |w| state(w, BROKEN) == Some(MediaState::Failed)));
}

#[test]
fn a_missing_avatar_fails_without_asking_again() {
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room("!a:example.org", Some(FACE)), vec![]);
    let mut app = signed_in(client);

    assert!(run_until(&mut app, |w| state(w, FACE) == Some(MediaState::Failed)));
    for _ in 0..20 {
        app.update();
    }
    assert_eq!(state(app.world(), FACE), Some(MediaState::Failed));
}
